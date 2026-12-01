import { describe, expect, it } from 'vitest';
import { createElement, Fragment } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { loadMath, MATH_DISPLAY_INLINE, MATH_DOLLAR, MATH_PAREN, MATH_UP_TO, mathBlockAt, opensMathBlock } from './math';

const INLINE_MATH = new RegExp(`${MATH_DISPLAY_INLINE}|${MATH_PAREN}|${MATH_DOLLAR}`, 'g');
const matches = (text: string) => [...text.matchAll(INLINE_MATH)].map((m) => (m[1] ?? m[2] ?? m[3]).trim());

describe('inline math delimiters', () => {
  it('matches inline LaTeX in $…$, \\(…\\) and $$…$$', () => {
    expect(matches('With $n$ options, a judge awards $n - 1$ points for 1st place, $n - 2$ for 2nd, down to $0$ for last.')).toEqual([
      'n',
      'n - 1',
      'n - 2',
      '0',
    ]);
    expect(matches('Complexity is \\(O(n \\log n)\\), or \\( \\alpha + \\beta \\), and $$E = mc^2$$ inline.')).toEqual([
      'O(n \\log n)',
      '\\alpha + \\beta',
      'E = mc^2',
    ]);
    expect(matches('Punctuation around ($n$), $n$-axis, $n$, and "$x$".')).toEqual(['n', 'n', 'n', 'x']);
    expect(matches('Escaped dollar inside math: $\\text{\\$5}$ and ${n \\choose k}$.')).toEqual(['\\text{\\$5}', '{n \\choose k}']);
    expect(matches('Costs $5 for $n$ items and $100–$200 for $2^n$ samples.')).toEqual(['n', '2^n']);
    expect(matches('Unclosed \\(foo then \\(x + 1\\) still matches.')).toEqual(['x + 1']);
  });

  it('leaves currency, shell variables, identifiers and escaped dollars alone', () => {
    for (const text of [
      'Costs $5 to $10.',
      'Between $5-$10 or $100–$200.',
      'Around ($5) and ($10), or $5.00 and $10.50.',
      '$HOME/$USER and $HOME and $PATH',
      '${foo}/${bar} and ${a}-${b} and ${a} or ${b}',
      'foo$bar$baz and $1/$2',
      'Escaped \\$n\\$ and bare $$$ and $$',
      'Spaces: $ n $ and $ a + b $',
    ]) {
      expect(matches(text), text).toEqual([]);
    }
  });
});

describe('display math blocks', () => {
  it('reads single-line and multi-line $$ and \\[ blocks', () => {
    expect(mathBlockAt(['$$\\sum_{i=1}^{n} i = \\frac{n(n+1)}{2}$$'], 0)).toEqual({
      text: '\\sum_{i=1}^{n} i = \\frac{n(n+1)}{2}',
      closed: true,
      raw: '$$\\sum_{i=1}^{n} i = \\frac{n(n+1)}{2}$$',
      next: 1,
    });
    expect(mathBlockAt(['$$', 'x = \\frac{-b}{2a}', '$$', 'after'], 0)).toEqual({
      text: 'x = \\frac{-b}{2a}',
      closed: true,
      raw: '$$\nx = \\frac{-b}{2a}\n$$',
      next: 3,
    });
    expect(mathBlockAt(['\\[', 'a^2 + b^2 = c^2', '\\]'], 0)).toEqual({
      text: 'a^2 + b^2 = c^2',
      closed: true,
      raw: '\\[\na^2 + b^2 = c^2\n\\]',
      next: 3,
    });
    expect(mathBlockAt(['\\[ E = mc^2 \\]'], 0)).toEqual({
      text: 'E = mc^2',
      closed: true,
      raw: '\\[ E = mc^2 \\]',
      next: 1,
    });
  });

  it('marks unclosed streaming blocks as not closed and ignores escaped Markdown brackets', () => {
    expect(mathBlockAt(['$$', '\\sum_{i=1}^{n}'], 0)).toEqual({
      text: '\\sum_{i=1}^{n}',
      closed: false,
      raw: '$$\n\\sum_{i=1}^{n}',
      next: 2,
    });
    expect(opensMathBlock('\\[P1\\]')).toBe(false);
    expect(mathBlockAt(['\\[P1\\]'], 0)).toBeNull();
    expect(opensMathBlock('$$   $$')).toBe(false);
  });
});

describe('Temml MathML engine', () => {
  it('renders inline and display LaTeX to native MathML React elements and caches the result', async () => {
    const engine = await loadMath();
    const inlineNode = engine.render('n - 1', false);
    expect(inlineNode).not.toBeNull();
    // Repeated lookups return the exact cached React element tree.
    expect(engine.render('n - 1', false)).toBe(inlineNode);
    const inlineHtml = renderToStaticMarkup(createElement(Fragment, null, inlineNode));
    expect(inlineHtml).toContain('<math');
    expect(inlineHtml).toContain('<mi>n</mi>');
    expect(inlineHtml).toContain('<mn>1</mn>');

    const displayNode = engine.render('\\frac{n(n-1)}{2}', true);
    expect(displayNode).not.toBeNull();
    const displayHtml = renderToStaticMarkup(createElement(Fragment, null, displayNode));
    expect(displayHtml).toContain('display="block"');
    expect(displayHtml).toContain('<mfrac>');
  });

  it('returns null for invalid, empty, oversize or untrusted LaTeX', async () => {
    const engine = await loadMath();
    expect(engine.render('', false)).toBeNull();
    expect(engine.render('   ', true)).toBeNull();
    expect(engine.render('\\frac{1}', false)).toBeNull();
    expect(engine.render('\\notarealcommand', false)).toBeNull();
    expect(engine.render('x'.repeat(MATH_UP_TO + 1), false)).toBeNull();
    // trust: false rejects \href links.
    expect(engine.render('\\href{https://evil.example}{click}', false)).toBeNull();
  });
});
