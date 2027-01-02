import { describe, expect, it } from 'vitest';
import { createElement, Fragment, isValidElement, type ReactNode } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { blocks, inline, linked, Markdown, MarkdownLine } from './Markdown';
import { loadMath } from '../math';
import { FileChip, ImagesFrom, KeptImage } from './DescriptionEditor';
import { LocalImage } from './LocalImage';
import { prLabel, prRefOf } from '../prLinks';
import * as fx from '../testing/fixtures';
import { usePrLinks } from './PrLink';

/** The web links in a line, as [the words they show, url], found through their elements. A bare
 *  link shows its URL, or a PR's as GitHub shortens it unless it's `plain`. */
function links(nodes: ReactNode[]): [string, string][] {
  const out: [string, string][] = [];
  const text = (n: ReactNode): string => (Array.isArray(n) ? n.map(text).join('') : isValidElement<{ children?: ReactNode }>(n) ? text(n.props.children) : n == null || typeof n === 'boolean' ? '' : String(n));
  const walk = (n: ReactNode) => {
    if (Array.isArray(n)) n.forEach(walk);
    else if (isValidElement<{ url?: string; plain?: boolean; children?: ReactNode }>(n)) {
      const { url, plain } = n.props;
      if (url) out.push([n.props.children == null ? (prRefOf(url) && !plain ? prLabel(prRefOf(url)!) : url) : text(n.props.children), url]);
      walk(n.props.children);
    }
  };
  walk(nodes);
  return out;
}

describe('inline', () => {
  it('makes web links clickable, bare or written as links, and leaves others as text', () => {
    expect(links(inline('See https://github.com/a/b/pull/12. Or [the docs](https://x.dev/a_b) and <https://y.io>.'))).toEqual([
      ['b#12', 'https://github.com/a/b/pull/12'],
      ['the docs', 'https://x.dev/a_b'],
      ['https://y.io', 'https://y.io'],
    ]);
    expect(links(inline('[file](src/a.ts) and `https://in.code`'))).toEqual([]);
    expect(links(inline('**(https://bold.example/x)**'))).toEqual([['https://bold.example/x', 'https://bold.example/x']]);
  });

  it("doesn't put a link inside a link", () => {
    expect(links(inline('[https://a.io](https://a.io)'))).toEqual([['https://a.io', 'https://a.io']]);
  });

  it('shows a file or an image Codealong keeps as a prompt of yours does, and any other image as a photo and its link', () => {
    const kept = inline('The log is [run.log](files/0123456789abcdef/run.log): ![shot](images/0123456789abcdef.png)');
    const props = (type: unknown) => kept.filter((n) => isValidElement(n) && n.type === type).map((n) => (isValidElement<Record<string, unknown>>(n) ? n.props : null));
    expect(props(FileChip)).toEqual([{ name: 'run.log', path: 'files/0123456789abcdef/run.log' }]);
    expect(props(KeptImage)).toEqual([{ name: '0123456789abcdef.png', alt: 'shot' }]);
    // Not one it keeps: a photo, then its link's words, a web link opening, with no `!` left over.
    expect(links(inline('![chart](https://a.io/c.png) and ![x](images/elsewhere.png)'))).toEqual([['chart', 'https://a.io/c.png']]);
    const text = (n: ReactNode): string => (Array.isArray(n) ? n.map(text).join('') : isValidElement<{ children?: ReactNode }>(n) ? text(n.props.children) : n == null ? '' : String(n));
    expect(text(inline('![x](images/elsewhere.mp4) [y](files/nope/y)'))).toBe('x y');
    // One written from a folder, which may be found from where its session works, reads the same
    // until it is.
    expect(renderToStaticMarkup(createElement(Fragment, null, ...inline('![x](images/elsewhere.png)')))).toMatch(/^<span class="ca-md-imglink"[^>]*><svg[\s\S]*<\/svg>x<\/span>$/);
    const html = renderToStaticMarkup(createElement(Fragment, null, ...inline('See ![Router (H2D)](https://a.io/r.jpg).')));
    expect(html).not.toContain('!');
    expect(html).toMatch(/^See <span class="ca-md-imglink"><svg[^>]*class="ca-icon[^"]*"[\s\S]*<\/svg><a class="ca-md-a" href="https:\/\/a.io\/r.jpg"[^>]*>Router \(H2D\)<\/a><\/span>\.$/);
    // With no words, it's called an image rather than left as `[](…)`.
    expect(links(inline('![](https://a.io/c.png)'))).toEqual([['image', 'https://a.io/c.png']]);
  });
});

describe('linked', () => {
  /** What the nodes read as: output must keep every character. */
  const words = (nodes: ReactNode[]) => nodes.map((n) => (isValidElement<{ url: string }>(n) ? n.props.url : String(n))).join('');

  it('makes the web links in a tool’s output clickable and keeps its text as it was', () => {
    const published = 'Published /private/tmp/x/security-dashboard.html at https://claude.ai/artifact/ExampleArtifactId00001 (Version 9, version id 1790960406-8f4f)\n\nTo update: publish the same file path here.';
    expect(links(linked(published))).toEqual([['https://claude.ai/artifact/ExampleArtifactId00001', 'https://claude.ai/artifact/ExampleArtifactId00001']]);
    expect(words(linked(published))).toBe(published);
    // A PR's link reads as it was printed, not as GitHub shortens it.
    expect(links(linked('https://github.com/a/b/pull/12\n'))).toEqual([['https://github.com/a/b/pull/12', 'https://github.com/a/b/pull/12']]);
  });

  it('ends a link where JSON does', () => {
    const json = '{"url":"https://a.dev/x?y=1","title":"T"}\n{"href": "https://b.dev/p_q",\n "note": "see https://c.dev/end."}\n"https:\\/\\/escaped.dev"';
    expect(links(linked(json)).map(([, url]) => url)).toEqual(['https://a.dev/x?y=1', 'https://b.dev/p_q', 'https://c.dev/end']);
    expect(words(linked(json))).toBe(json);
    expect(linked('no links here')).toEqual(['no links here']);
  });
});

describe('blocks', () => {
  /** An item that's one paragraph, as the parser reads one. */
  const para = (text: string) => [{ kind: 'para', text }];

  it('reads headings, lists, code and paragraphs the way agents write them', () => {
    const b = blocks("Here's a plan.\n\n## What I found\n\n- **One** thing\n  wraps on\n- `two`\n\n1. first\n2. second\n\n```\ncargo test\n```\n> a quote\n---\nlast line");
    expect(b.map((x) => x.kind)).toEqual(['para', 'heading', 'list', 'list', 'code', 'quote', 'rule', 'para']);
    expect(b[2]).toEqual({ kind: 'list', ordered: false, items: [para('**One** thing wraps on'), para('`two`')] });
    expect(b[3]).toEqual({ kind: 'list', ordered: true, items: [para('first'), para('second')] });
    expect(b[4]).toEqual({ kind: 'code', text: 'cargo test', lang: '', closed: true, shell: false, session: false, bare: true });
  });

  it('reads a code block in a list as part of its item, and the list going on after it', () => {
    const b = blocks('Then:\n1. Run this:\n   ```bash\n   cd app &&\n     npm test\n   ```\n2. Check the output.');
    expect(b).toEqual([
      { kind: 'para', text: 'Then:' },
      {
        kind: 'list',
        ordered: true,
        items: [[{ kind: 'para', text: 'Run this:' }, { kind: 'code', text: 'cd app &&\n  npm test', lang: 'bash', closed: true, shell: true, session: false, bare: false }], para('Check the output.')],
      },
    ]);
  });

  it('nests a list indented under an item, and the paragraph under it, as Claude Code writes them', () => {
    // A reply that came out flat, its sub-items beside their items and its paragraph out of the
    // list (2026-10-08).
    const src = [
      '- **For a code review, effort sets how many checks the planner proposes:**',
      '  - Quick: about 10.',
      '  - Deep: also every interface.',
      '',
      '  The approval card would say what the next level adds.',
      "- **A customer's own list has no effort setting.** The list is the scope.",
      '- **"Only P1s" isn\'t effort.** It fits in two places:',
      '  - the list;',
      '  - a filter.',
    ].join('\n');
    expect(blocks(src)).toEqual([
      {
        kind: 'list',
        ordered: false,
        items: [
          [
            { kind: 'para', text: '**For a code review, effort sets how many checks the planner proposes:**' },
            { kind: 'list', ordered: false, items: [para('Quick: about 10.'), para('Deep: also every interface.')] },
            { kind: 'para', text: 'The approval card would say what the next level adds.' },
          ],
          para("**A customer's own list has no effort setting.** The list is the scope."),
          [{ kind: 'para', text: '**"Only P1s" isn\'t effort.** It fits in two places:' }, { kind: 'list', ordered: false, items: [para('the list;'), para('a filter.')] }],
        ],
      },
    ]);
  });

  it('keeps items a blank line apart in one list, and starts another where the kind changes', () => {
    expect(blocks('1. one\n\n2. two\n\n- a')).toEqual([
      { kind: 'list', ordered: true, items: [para('one'), para('two')] },
      { kind: 'list', ordered: false, items: [para('a')] },
    ]);
    // A numbered list that starts later keeps its number, and lists nest three deep.
    expect(blocks('3. three\n   - a\n     - b\n\nafter')).toEqual([
      {
        kind: 'list',
        ordered: true,
        start: 3,
        items: [[{ kind: 'para', text: 'three' }, { kind: 'list', ordered: false, items: [[{ kind: 'para', text: 'a' }, { kind: 'list', ordered: false, items: [para('b')] }]] }]],
      },
      { kind: 'para', text: 'after' },
    ]);
  });

  it('keeps a code block whole in its item, however its lines are indented', () => {
    expect(blocks('- Run:\n  ```\nmake all\n  ```\n- Then check.')).toEqual([
      { kind: 'list', ordered: false, items: [[{ kind: 'para', text: 'Run:' }, { kind: 'code', text: 'make all', lang: '', closed: true, shell: false, session: false, bare: true }], para('Then check.')] },
    ]);
  });

  it('marks finished shell blocks, which can run, and no others', () => {
    const shell = (src: string) => blocks(src).map((b) => b.kind === 'code' && b.shell);
    expect(shell('```bash\nnpm test\n```')).toEqual([true]);
    expect(shell('  ```sh title="build"\n  make\n  ```')).toEqual([true]);
    expect(shell('```\nnpm test\n```\n\n```ts\nconst a = 1;\n```\n\n```console\n$ ls\na.txt\n```')).toEqual([false, false, false]);
    // Still being written: the reply streams in.
    expect(blocks('Run:\n```bash\nnpm te')).toEqual([{ kind: 'para', text: 'Run:' }, { kind: 'code', text: 'npm te', lang: 'bash', closed: false, shell: false, session: false, bare: false }]);
  });

  it('marks finished blocks with no language, which run if they hold commands', () => {
    const bare = (src: string) => blocks(src).map((b) => b.kind === 'code' && b.bare);
    expect(bare('```\ngit pull --ff-only\n```\n\n```bash\nnpm test\n```\n\n```toml\n[a]\n```')).toEqual([true, false, false]);
    // A block led by ! is one already; one still being written isn't yet.
    expect(bare('```\n! npm test\n```\n\n```\nnpm te')).toEqual([false, false]);
  });

  it('keeps a fence’s language, its first word in lower case, for its colors once it’s closed', () => {
    const langs = (src: string) => blocks(src).map((b) => b.kind === 'code' && [b.lang, b.closed]);
    expect(langs('```TypeScript\nconst a = 1;\n```\n\n```sh title="build"\nmake\n```\n\n```\nplain\n```')).toEqual([
      ['typescript', true],
      ['sh', true],
      ['', true],
    ]);
    // Still being written: a reply streaming in.
    expect(langs('```rust\nfn ma')).toEqual([['rust', false]]);
  });

  it('marks a block led by ! as a command for the shell of the session', () => {
    const marks = (src: string) => blocks(src).map((b) => b.kind === 'code' && [b.shell, b.session]);
    // As an agent writes one for you to run in the session (2026-10-07), with no language or a shell's.
    expect(marks('To send it, run:\n\n```\n! cd /w && node scripts/notify.mjs send\n```')).toEqual([false, [true, true]]);
    expect(marks('```bash\n!npm test\n```')).toEqual([[true, true]]);
    // Not in another language, nor while it's still being written.
    expect(marks('```js\n!done && go()\n```')).toEqual([[false, false]]);
    expect(marks('```\n! npm te')).toEqual([[false, false]]);
  });

  it('reads tables, with alignment, ragged rows and pipes in code', () => {
    const b = blocks('Results:\n| File | Lines | Note |\n|:--|--:|:-:|\n| `a.ts` | 12 | uses `x | y` |\n| b.ts | 3 |\n\nafter');
    expect(b.map((x) => x.kind)).toEqual(['para', 'table', 'para']);
    expect(b[1]).toEqual({
      kind: 'table',
      align: ['left', 'right', 'center'],
      head: ['File', 'Lines', 'Note'],
      rows: [
        ['`a.ts`', '12', 'uses `x | y`'],
        ['b.ts', '3', ''],
      ],
    });
  });

  it("doesn't read a pipe over a rule as a table", () => {
    expect(blocks('a | b\n---').some((x) => x.kind === 'table')).toBe(false);
  });

  it('reads a list written as HTML in a table’s cell, and a <br> as a line break', () => {
    const b = blocks('| Repo | Checks |\n|---|---|\n| **atlas** | <ul><li>Access review, Sundays</li><li>`npm audit`</li></ul> |\n| kestrel | `a`<br>`b` |');
    expect(b).toEqual([
      {
        kind: 'table',
        align: [null, null],
        head: ['Repo', 'Checks'],
        rows: [
          ['**atlas**', [{ kind: 'list', ordered: false, items: [para('Access review, Sundays'), para('`npm audit`')] }]],
          ['kestrel', '`a`\u{2028}`b`'],
        ],
      },
    ]);
    // Alone on its line it's a gap, and at the end nothing: agents end a reply on one.
    expect(blocks('It lands once they pass.\n\n<br>')).toEqual(para('It lands once they pass.'));
    expect(blocks('One.\n<br>\nTwo.<br/>')).toEqual([...para('One.'), ...para('Two.')]);
    // In code it's what's written, and so is all of a prompt.
    expect(blocks('```html\n<br>\n```')[0]).toMatchObject({ kind: 'code', text: '<br>' });
    const typed = '| a |\n|---|\n| x<br>y |\n| <ul><li>z</li></ul> |\n\nDrop the <br> here\n<br>';
    expect(blocks(typed, true)).toEqual([
      { kind: 'table', align: [null], head: ['a'], rows: [['x<br>y'], ['<ul><li>z</li></ul>']] },
      { kind: 'para', text: 'Drop the <br> here\n<br>' },
    ]);
  });

  it('keeps a prompt’s lines and their indentation, where a reply’s are joined', () => {
    // A pasted error, an item that goes on under itself, a quote: as typed (2026-11-03).
    const src = 'The build fails with\nerror: no such file\n    at load (a.js:1)   \n\n- one\n  wraps here\n> quoted\n> on two lines\n\n## Then';
    expect(blocks(src)).toEqual([
      { kind: 'para', text: 'The build fails with error: no such file at load (a.js:1)' },
      { kind: 'list', ordered: false, items: [para('one wraps here')] },
      { kind: 'quote', text: 'quoted on two lines' },
      { kind: 'heading', level: 2, text: 'Then' },
    ]);
    expect(blocks(src, true)).toEqual([
      { kind: 'para', text: 'The build fails with\nerror: no such file\n    at load (a.js:1)' },
      { kind: 'list', ordered: false, items: [para('one\nwraps here')] },
      { kind: 'quote', text: 'quoted\non two lines' },
      { kind: 'heading', level: 2, text: 'Then' },
    ]);
  });
});

describe('emphasis', () => {
  const html = (text: string) => renderToStaticMarkup(createElement(Fragment, null, ...inline(text)));

  it('draws bold and italics that open at a word’s edge', () => {
    expect(html('**Plan:** run it, *then* check *“both”* and __again__ (*all of it*).')).toBe('<strong>Plan:</strong> run it, <em>then</em> check <em>“both”</em> and <strong>again</strong> (<em>all of it</em>).');
    expect(html('**1,204 calls at 09:10 UTC**, about **(40–90)** a minute')).toBe('<strong>1,204 calls at 09:10 UTC</strong>, about <strong>(40–90)</strong> a minute');
    // A word can go on after one, and one can end on a slash, as agents write them.
    expect(html('the **PR**s, **3**x faster, *re*-run')).toBe('the <strong>PR</strong>s, <strong>3</strong>x faster, <em>re</em>-run');
    // Bold can be part of a word, as Markdown has it.
    expect(html('the light**house** at night')).toBe('the light<strong>house</strong> at night');
    expect(html('**See tests/** and **The *our* part**')).toBe('<strong>See tests/</strong> and **The <em>our</em> part**');
  });

  it('leaves the globs and paths prompts write without backticks as they are', () => {
    // As prompts write them, where the marks were read as italics before (2026-11-03).
    for (const text of [
      'Read apps/api/*, /internal/* and libs/*.',
      'its rows: AB-*, CD-*, EF-*.',
      'Button*.tsx and button*.tsx',
      'any notes/*draft* there',
      'every src/**/*.ts and lib/**/*.ts',
      '(and their *.spec.tsx) or ~/.claude*, ~/.codex*',
      'a * b * c, 2*3*4 and f(*args, **kwargs)',
      'in src/__tests__ and a__b__c',
    ])
      expect(inline(text)).toEqual([text]);
  });
});

describe('Markdown', () => {
  // Without the preload React's server markup puts ahead of an image.
  const html = (text: string, written?: boolean) => renderToStaticMarkup(createElement(Markdown, { text, written })).replace(/^(<link rel="preload"[^>]*>)+/, '');

  it('marks a prompt as written', () => {
    expect(html('one\ntwo', true)).toBe('<div class="ca-md is-written"><p>one\ntwo</p></div>');
    expect(html('one\ntwo')).toBe('<div class="ca-md"><p>one two</p></div>');
  });

  it('draws a cell’s list with its marks and links, and nothing else an agent writes as a tag', () => {
    const cell = (text: string) => /<td>(.*)<\/td>/.exec(html(`| a |\n|---|\n| ${text} |`))?.[1];
    expect(cell('<ul><li>**Weekly**, by `cron`</li><li>Daily<ol><li>first</li></ol></li></ul>')).toBe(
      '<ul><li><strong>Weekly</strong>, by <code class="ca-ic">cron</code></li><li>Daily<ol><li>first</li></ol></li></ul>',
    );
    expect(cell('Two:<ul><li>one</li></ul>and more')).toBe('Two:<ul><li>one</li></ul><p>and more</p>');
    expect(cell('**one<br>two**')).toBe('<strong>one<br/>two</strong>');
    expect(cell('<img src=x onerror=go()><b>hi</b>')).toBe('&lt;img src=x onerror=go()&gt;&lt;b&gt;hi&lt;/b&gt;');
    expect(html('one<br>two, an `Array<br>` and a <task-notification>')).toBe('<div class="ca-md"><p>one<br/>two, an <code class="ca-ic">Array&lt;br&gt;</code> and a &lt;task-notification&gt;</p></div>');
  });

  it('runs a label’s lines together at a <br> too', () => {
    expect(renderToStaticMarkup(createElement(MarkdownLine, { text: 'Merge it?<br>It’s green' }))).toBe('Merge it? It’s green');
  });

  it('puts the images Codealong keeps on lines of their own between a paragraph’s words', () => {
    const shot = '![image](images/0123456789abcdef.png)';
    const image = /<button type="button" class="ca-desc-img"[^>]*><img[^>]*><\/button>/g;
    const laid = html(`Why is this cut off?\n${shot}\n${shot}\nand this`, true).replace(image, '<image/>');
    expect(laid).toBe('<div class="ca-md is-written"><div class="ca-md-para"><p>Why is this cut off?</p><image/><image/><p>and this</p></div></div>');
    // Pasted in the middle of a line, as Claude Code's [Image #1] is; two side by side.
    expect(html(`Before ${shot} and after ${shot} ${shot}`).replace(image, '<image/>')).toBe('<div class="ca-md"><div class="ca-md-para"><p>Before </p><image/><p> and after </p><image/><image/></div></div>');
    // The words keep their indentation.
    expect(html(`    at load (a.js:1)\n${shot}`, true).replace(image, '<image/>')).toBe('<div class="ca-md is-written"><div class="ca-md-para"><p>    at load (a.js:1)</p><image/></div></div>');
  });
});

describe('Codex directives', () => {
  it('reads a writing block as a card holding its Markdown, up to the ::: that closes it', () => {
    const b = blocks('Here’s a prompt you can paste:\n:::writing{variant="standard" id="83147"}\nW&M 3 is **done**.\n\n- a\n- b\n:::\nAfter.');
    expect(b.map((x) => x.kind)).toEqual(['para', 'card', 'para']);
    expect(b[1]).toEqual({ kind: 'card', name: 'writing', attrs: { variant: 'standard', id: '83147' }, text: 'W&M 3 is **done**.\n\n- a\n- b' });
  });

  it('keeps a ::: inside a code block in a card, and a card still being written holds the rest', () => {
    const b = blocks(':::writing{variant="document" id="1"}\n```\n:::\n```\nmore');
    expect(b).toEqual([{ kind: 'card', name: 'writing', attrs: { variant: 'document', id: '1' }, text: '```\n:::\n```\nmore' }]);
    // Another directive's block is a card too, with no attributes.
    expect(blocks(':::note\nHeads up.\n:::')).toEqual([{ kind: 'card', name: 'note', attrs: {}, text: 'Heads up.' }]);
  });

  it('reads a code comment alone on its line, and another directive alone on its line', () => {
    const b = blocks('Two findings:\n::code-comment{title="[P2] Off-by-one" body="Past the end at 0." file="/w/foo.ts" start=10 end=11}\n::created-thread{threadId="t1"}');
    expect(b).toEqual([
      { kind: 'para', text: 'Two findings:' },
      { kind: 'leaves', leaves: [{ name: 'code-comment', attrs: { title: '[P2] Off-by-one', body: 'Past the end at 0.', file: '/w/foo.ts', start: '10', end: '11' } }] },
      { kind: 'leaves', leaves: [{ name: 'created-thread', attrs: { threadId: 't1' } }] },
    ]);
    // One that ends a paragraph, as the browser's does at the end of a reply.
    expect(blocks('Retried after the build.\n::browser-complete{title="Checked Codealong window availability"}')).toEqual([
      { kind: 'para', text: 'Retried after the build.' },
      { kind: 'leaves', leaves: [{ name: 'browser-complete', attrs: { title: 'Checked Codealong window availability' } }] },
    ]);
  });

  it('reads steps in git one after another in one folder as one row', () => {
    const at = (cwd: string) => `cwd="${cwd}"`;
    const reply = ['Done.', '', `::git-stage{${at('/w/app')}}`, '', `::git-commit{${at('/w/app')}}`, `::git-push{${at('/w/app')} branch="app"}`, `::git-create-pr{${at('/w/app')} branch="app" url="https://github.com/northwind/app/pull/871" isDraft=false}`, `::git-push{${at('/w/site')} branch="main"}`].join('\n');
    const b = blocks(reply);
    expect(b.map((x) => (x.kind === 'leaves' ? x.leaves.map((l) => l.name) : x.kind))).toEqual(['para', ['git-stage', 'git-commit', 'git-push', 'git-create-pr'], ['git-push']]);
  });

  it('leaves what only looks like a directive as text, and a directive in code as code', () => {
    // CSS alone on a line, under a name Codex doesn't write, has no attributes to read.
    expect(blocks('::selection{color:red}')).toEqual([{ kind: 'para', text: '::selection{color:red}' }]);
    // A name it doesn't know, with attributes, is one.
    expect(blocks('::thread-renamed{title="Billing"}')).toEqual([{ kind: 'leaves', leaves: [{ name: 'thread-renamed', attrs: { title: 'Billing' } }] }]);
    expect(blocks('```\n::git-push{cwd="/w" branch="main"}\n```').map((x) => x.kind)).toEqual(['code']);
    // Mid-line it's words, and so are two on one line, or words after one, rather than the rest going unseen.
    expect(blocks('Then ::git-push{cwd="/w"} ran.')).toEqual([{ kind: 'para', text: 'Then ::git-push{cwd="/w"} ran.' }]);
    expect(blocks('::git-stage{cwd="/w"} ::git-commit{cwd="/w"}')).toEqual([{ kind: 'para', text: '::git-stage{cwd="/w"} ::git-commit{cwd="/w"}' }]);
    // A quoted value holds its braces.
    expect(blocks('::inbox-item{title="Fix {a}" summary="b"}')).toEqual([{ kind: 'leaves', leaves: [{ name: 'inbox-item', attrs: { title: 'Fix {a}', summary: 'b' } }] }]);
    // What isn't attributes stays text however long it runs: read so that it could split many
    // ways, this never finished.
    const run = `::x{${'ab='.repeat(200)}"}`;
    expect(blocks(run)).toEqual([{ kind: 'para', text: run }]);
  });

  it('draws each directive alone on its line as Codex’s app shows it', () => {
    // A PR a step opened is PrLink's to draw, which wants a page; directives.test.ts reads its words.
    const reply = [
      '::git-stage{cwd="/w/app"}',
      '::git-commit{cwd="/w/app"}',
      '::git-create-branch{cwd="/w/app" branch="codex/fix"}',
      '::git-push{cwd="/w/app" branch="codex/fix"}',
      '',
      '::inbox-item{title="No PRs awaiting review" summary="Check again on the next run"}',
      '',
      '::browser-complete{title="Checked the sign-in page"}',
      '',
      '::archive-thread{}',
      '',
      '::thread-purpose-changed{summary="Now tracks billing"}',
    ].join('\n');
    const text = renderToStaticMarkup(createElement(Markdown, { text: reply }))
      .replace(/<[^>]+>/g, '|')
      .replace(/\|+/g, '|');
    expect(text).toBe('|Staged|Committed|Created branch |codex/fix|Pushed |codex/fix|No PRs awaiting review|Check again on the next run|Checked the sign-in page|Archived this chat|Thread purpose changed|Now tracks billing|');
  });
  it('draws a follow-up and a cited file in a line as theirs', () => {
    const props = (nodes: ReactNode[]) => nodes.filter((n) => isValidElement(n)).map((n) => n.props as Record<string, unknown>);
    expect(props(inline('- :codex-followup[Fix image downloads]{prompt="Implement the \\"download\\" fix. Do not push."}'))).toEqual([{ label: 'Fix image downloads', prompt: 'Implement the "download" fix. Do not push.' }]);
    // A cited file opens on a click, but not inside a link's text, where the link takes it.
    expect(props(inline(':codex-file-citation{path="/Users/me/Bldg 742/Architectural.pdf" purpose="source"}'))).toEqual([{ path: '/Users/me/Bldg 742/Architectural.pdf', opens: true }]);
    expect(props(inline(':codex-file-citation{path="/a/b.pdf"}', false))).toEqual([{ path: '/a/b.pdf', opens: false }]);
    // In code it's code, and in a word or a URL it's the word's.
    expect(props(inline('`:codex-followup[a]{prompt="b"}`')).map((p) => p.children)).toEqual([':codex-followup[a]{prompt="b"}']);
    expect(props(inline('x:codex-file-citation{path="/a"}'))).toEqual([]);
    // A mark where it answers a passage you annotated, which leaves the marks after it as they are.
    expect(props(inline('Fixed :codex-annotation{index="2" id="a1"} and *this*.')).map((p) => p.children)).toEqual(['Annotation 2', ['this']]);
  });
});

describe('links to a session or a todo', () => {
  const asking = fx.session({ key: 'claude:claude:0e0b493b-aaaa', title: 'Fix the parser', status: 'needs' });
  const lane = fx.lane({ id: '/r/app', sessions: [asking] });
  const todo = fx.todo({ id: 't-mw9gxqs56cwt', title: 'Ship the parser', status: 'in-progress' });
  const schedule = { id: 's-ops12345', name: 'Ops alerts', whenWords: 'Every 15m', paused: false } as unknown as NonNullable<ReturnType<typeof fx.board>['schedules']>[number];
  const bot = { id: 'b-ops12345', slug: 'ops-watch', name: 'Ops Watch', paused: false } as unknown as NonNullable<ReturnType<typeof fx.board>['bots']>[number];
  const actions = { showSession: () => {}, openSession: () => {}, sessionMenu: () => {}, prMenu: () => {} };
  /** A window that lists the session, todo, schedule, and bot, or one with nothing read yet. */
  function Window({ text, read }: { text: string; read: boolean }) {
    usePrLinks([], read ? [lane] : [], actions, read ? fx.board({ lanes: [lane], todos: [todo], schedules: [schedule], bots: [bot] }) : null);
    return createElement(Markdown, { text });
  }
  /** The page's words and links, without the marks ahead of a link's words. */
  const html = (text: string, read = true) =>
    renderToStaticMarkup(createElement(Window, { text, read }))
      .replace(/^(<link rel="preload"[^>]*>)+/, '')
      .replace(/<span class="ca-sesslink-marks">.*?<\/span>/g, '<marks/>')
      .replace(/<svg class="ca-todoglyph[^>]*>.*?<\/svg>/g, '<box/>')
      .replace(/<svg[^>]*ca-schedlink-icon[^>]*>.*?<\/svg>/g, '<cal/>')
      .replace(/<span class="ca-botlink-icon">.*?<\/span>/g, '<bot/>');
  const TODO_TITLE = 'title="Todo · In progress: Ship the parser\nClick to show it in Todo"';
  const SCHED_TITLE = 'title="Schedule · Ops alerts (Every 15m)\nClick to show in Schedules"';
  const BOT_TITLE = 'title="Bot · Ops Watch (bot:ops-watch)\nClick to show"';

  it('draws one written as a link with its words, and a bare one as its title', () => {
    expect(html('**[the parser session](codealong://session/claude:claude:0e0b493b-aaaa):** asks you.')).toBe(
      '<div class="ca-md"><p><strong><a class="ca-md-a ca-sesslink" href="codealong://session/claude:claude:0e0b493b-aaaa"><marks/>the parser session</a>:</strong> asks you.</p></div>',
    );
    // By the start of its id, as the command takes one; the link is its whole key.
    expect(html('See codealong://session/0e0b493b.')).toBe('<div class="ca-md"><p>See <a class="ca-md-a ca-sesslink" href="codealong://session/claude:claude:0e0b493b-aaaa"><marks/>Fix the parser</a>.</p></div>');
    expect(html('[Its todo](codealong://todo/t-mw9gxqs56cwt) and codealong://todo/t-mw9gxqs56cwt')).toBe(
      `<div class="ca-md"><p><a class="ca-md-a ca-todolink" href="codealong://todo/t-mw9gxqs56cwt" ${TODO_TITLE}><box/>Its todo</a> and <a class="ca-md-a ca-todolink" href="codealong://todo/t-mw9gxqs56cwt" ${TODO_TITLE}><box/>Ship the parser</a></p></div>`,
    );
    expect(html('codealong://schedule/s-ops12345 and codealong://bot/ops-watch')).toBe(
      `<div class="ca-md"><p><a class="ca-md-a ca-schedlink" href="codealong://schedule/s-ops12345" ${SCHED_TITLE}><cal/>Ops alerts</a> and <a class="ca-md-a ca-botlink" href="codealong://bot/ops-watch" ${BOT_TITLE}><bot/>Ops Watch</a></p></div>`,
    );
  });

  it('draws a key, id, or bot handle written as code as a link, the code as written', () => {
    expect(html('Sent to `claude:claude:0e0b493b-aaaa` for `t-mw9gxqs56cwt`, `s-ops12345`, `bot:ops-watch`, not `claude:claude:gone` or `main`.')).toBe(
      `<div class="ca-md"><p>Sent to <a class="ca-sesslink is-plain" href="codealong://session/claude:claude:0e0b493b-aaaa"><code class="ca-ic ca-ic-path">claude:claude:0e0b493b-aaaa</code></a> for <a class="ca-todolink is-plain" href="codealong://todo/t-mw9gxqs56cwt" ${TODO_TITLE}><code class="ca-ic ca-ic-path">t-mw9gxqs56cwt</code></a>, <a class="ca-schedlink is-plain" href="codealong://schedule/s-ops12345" ${SCHED_TITLE}><code class="ca-ic ca-ic-path">s-ops12345</code></a>, <a class="ca-botlink is-plain" href="codealong://bot/ops-watch" ${BOT_TITLE}><code class="ca-ic ca-ic-path">bot:ops-watch</code></a>, not <code class="ca-ic">claude:claude:gone</code> or <code class="ca-ic">main</code>.</p></div>`,
    );
  });

  it('leaves one that names nothing the window knows as its words', () => {
    expect(html('[An old one](codealong://session/claude:claude:gone), codealong://todo/t-nosuchtodo1 and [a code](codealong://link/cal1abc).')).toBe('<div class="ca-md"><p>An old one, codealong://todo/t-nosuchtodo1 and a code.</p></div>');
    // Before the window has read the board, every link is its words.
    expect(html('[the parser session](codealong://session/claude:claude:0e0b493b-aaaa) and `claude:claude:0e0b493b-aaaa`', false)).toBe('<div class="ca-md"><p>the parser session and <code class="ca-ic">claude:claude:0e0b493b-aaaa</code></p></div>');
  });

  it('makes no link of one in a tool’s output or inside a link’s words', () => {
    expect(links(linked('{"link":"codealong://session/claude:claude:0e0b493b-aaaa"}'))).toEqual([]);
    expect(html('[see codealong://session/0e0b493b](https://x.dev)')).toBe('<div class="ca-md"><p><a class="ca-md-a" href="https://x.dev" title="https://x.dev">see codealong://session/0e0b493b</a></p></div>');
  });

  it('scopes bot links in a linked Mac’s transcript to that Mac instead of matching a shared local slug', () => {
    const miniBot = fx.session({ key: '@mini:claude:claude:m-orch', title: 'Mini Orchestrator', bot: { id: 'b-mini', slug: 'ops-watch', name: 'Mini Ops Watch', n: 1, current: true } });
    const miniLane = fx.lane({ id: '@mini:/r/app', sessions: [miniBot] });
    function AwayWindow({ text, away, withMini }: { text: string; away: string; withMini: boolean }) {
      const lanes = withMini ? [lane, miniLane] : [lane];
      usePrLinks([], lanes, actions, fx.board({ lanes: [lane], todos: [todo], schedules: [schedule], bots: [bot] }));
      return createElement(ImagesFrom.Provider, { value: away }, createElement(Markdown, { text }));
    }
    const awayHtml = (text: string, away: string, withMini: boolean) =>
      renderToStaticMarkup(createElement(AwayWindow, { text, away, withMini }))
        .replace(/^(<link rel="preload"[^>]*>)+/, '')
        .replace(/<span class="ca-botlink-icon">.*?<\/span>/g, '<bot/>');

    // Linked Mac without a live session for `ops-watch`: stays plain text rather than opening this Mac's bot.
    expect(awayHtml('Ask codealong://bot/ops-watch and `bot:ops-watch`.', 'mini', false)).toBe(
      '<div class="ca-md"><p>Ask codealong://bot/ops-watch and <code class="ca-ic">bot:ops-watch</code>.</p></div>',
    );
    // Linked Mac WITH its own live session for `ops-watch`: links to that Mac's session, not local `ops-watch`.
    expect(awayHtml('Ask codealong://bot/ops-watch.', 'mini', true)).toBe(
      '<div class="ca-md"><p>Ask <a class="ca-md-a ca-botlink" href="codealong://session/@mini:claude:claude:m-orch" title="Bot · Mini Ops Watch (bot:ops-watch)\nClick to show"><bot/>Mini Ops Watch</a>.</p></div>',
    );
  });
});

describe('local images and carousels', () => {
  it('renders absolute and file:// local images as LocalImage elements', () => {
    const nodes = inline('![Light](/Users/me/brain/light.png) and ![Dark](file:///Users/me/brain/dark%20mode.png)');
    const imgs = nodes
      .filter((n) => isValidElement(n) && n.type === LocalImage)
      .map((n) => (isValidElement<{ path: string; alt: string }>(n) ? n.props : null));
    expect(imgs).toEqual([
      { path: '/Users/me/brain/light.png', alt: 'Light' },
      { path: '/Users/me/brain/dark mode.png', alt: 'Dark' },
    ]);
  });

  it('parses 4-backtick carousel blocks with nested 3-backtick code fences', () => {
    const src = [
      '````carousel',
      '![Light](/Users/me/brain/light.png)',
      '<!-- slide -->',
      '```ts',
      'const x = 1;',
      '```',
      '````',
    ].join('\n');
    expect(blocks(src)).toEqual([
      {
        kind: 'carousel',
        slides: ['![Light](/Users/me/brain/light.png)', '```ts\nconst x = 1;\n```'],
      },
    ]);
  });
});

describe('LaTeX math', () => {
  const html = (text: string) => renderToStaticMarkup(createElement(Markdown, { text }));

  it('parses display math blocks after paragraphs, inside lists, and while streaming', () => {
    const src = [
      'The score is:',
      '$$',
      'S = \\sum_{i=1}^{n} (n - r_i)',
      '$$',
      '- Item with display math:',
      '  $$x^2 + y^2 = z^2$$',
      '',
      '$$',
      '\\frac{1}{2',
    ].join('\n');
    expect(blocks(src)).toEqual([
      { kind: 'para', text: 'The score is:' },
      { kind: 'math', text: 'S = \\sum_{i=1}^{n} (n - r_i)', closed: true, raw: '$$\nS = \\sum_{i=1}^{n} (n - r_i)\n$$' },
      {
        kind: 'list',
        ordered: false,
        items: [[{ kind: 'para', text: 'Item with display math:' }, { kind: 'math', text: 'x^2 + y^2 = z^2', closed: true, raw: '$$x^2 + y^2 = z^2$$' }]],
      },
      { kind: 'math', text: '\\frac{1}{2', closed: false, raw: '$$\n\\frac{1}{2' },
    ]);
  });

  it('renders inline and display math to native MathML and falls back cleanly on invalid or unclosed math', async () => {
    await loadMath();
    const borda = html('With $n$ options, a judge awards $n - 1$ points for 1st place, $n - 2$ for 2nd, down to $0$ for last.');
    expect(borda).toContain('<span class="ca-md-math"><math');
    expect(borda).toContain('<mi>n</mi>');
    expect(borda).not.toContain('$n$');

    // Asterisks, underscores and brackets inside math stay math rather than emphasis or links.
    const ops = html('Compute $a * b + c * d$, $x_1 + x_2$, and $f[0](x)$ inside **bold $n$**.');
    expect(ops).not.toContain('<em>');
    expect(ops).not.toContain('<a ');
    expect(ops).toContain('<strong>bold <span class="ca-md-math"><math');

    // Code spans win over math, currency stays untouched, and invalid/unclosed math falls back to raw text.
    const safe = html('Use `$n$` for $5 to $10, and $\\frac{1}$ falls back.\n\n$$\n\\sum_{i=1}');
    expect(safe).toContain('<code class="ca-ic">$n$</code>');
    expect(safe).toContain('for $5 to $10');
    expect(safe).toContain('<span class="ca-md-math-raw">$\\frac{1}$</span>');
    expect(safe).toContain('<p class="ca-md-math-raw">$$\n\\sum_{i=1}</p>');
  });
});

describe('a review an agent wrote', () => {
  const html = (text: string, written = false) => renderToStaticMarkup(createElement(Markdown, { text, written }));
  const REVIEW = 'Two problems.\n\n```review-comments\n[{"path":"src/ui/a.css","line":12,"body":"The title covers the link. Give `TitleField` one line."},{"path":"b.rs","line":3,"body":"This panics."}]\n```\n\nVerdict: request changes';

  it('is a card: its verdict, then each comment under the line it’s about', () => {
    const page = html(REVIEW);
    expect(page).toContain('<p>Two problems.</p>');
    expect(page).toMatch(/ca-md-verdict is-changes">.*?Request changes<\/span><span>2 comments<\/span>/);
    expect(page.replace(/<[^>]+>/g, '')).toContain('src/ui/a.css:12The title covers the link. Give TitleField one line.b.rs:3This panics.');
    expect(page).toContain('<strong>The title covers the link.</strong> Give <code class="ca-ic">TitleField</code> one line.');
    expect(page).not.toContain('Verdict:');
    expect(page).not.toContain('&quot;path&quot;');
  });

  it('says its verdict with no comments on lines', () => {
    expect(html('Nothing blocks merge.\n\nVerdict: approve')).toMatch(/^<div class="ca-md"><p>Nothing blocks merge\.<\/p>.*ca-md-verdict is-approve.*Approve<\/span><span>No comments<\/span>/);
  });

  it('shows as written while it’s being written, where it doesn’t read, and in a prompt of yours', () => {
    expect(html('```review-comments\n[{"path":"a.rs"')).toContain('<pre');
    expect(html('```review-comments\n[{"path":"a.rs"}]\n```')).toContain('&quot;path&quot;');
    const quoted = html(REVIEW, true);
    expect(quoted).toContain('&quot;path&quot;');
    expect(quoted).toContain('Verdict: request changes');
    expect(quoted).not.toContain('ca-md-review');
  });
});

describe('a reply’s headings', () => {
  const html = (text: string, written = false) => renderToStaticMarkup(createElement(Markdown, { text, written }));

  it('are its lines in bold over what they’re about too, as agents write them', () => {
    expect(html('**What changed**\n\n- One\n\n**Still to do**:\n\nTwo')).toMatch(/<p class="ca-md-h ca-md-h3">What changed<\/p>.*<p class="ca-md-h ca-md-h3">Still to do:<\/p>/);
  });

  it('aren’t a sentence in bold, the last line, one that goes on, or a line of a prompt', () => {
    for (const text of ['**It broke.**\n\nSo I fixed it.', '**Which one?**\n\nA or B.', 'Done.\n\n**What changed**', '**Build:** it passes.\n\nMore.']) expect(html(text), text).not.toContain('ca-md-h');
    expect(html('**What changed**\n\nTwo', true)).not.toContain('ca-md-h');
  });
});
