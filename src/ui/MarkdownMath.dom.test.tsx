// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { act, settle } from '../testing/dom';
import { createRoot } from 'react-dom/client';
import { Markdown } from './Markdown';

function mount(node: React.ReactNode) {
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  act(() => root.render(node));
  return {
    el,
    unmount: () => {
      act(() => root.unmount());
      el.remove();
    },
  };
}

describe('Markdown MathML rendering in DOM', () => {
  it('lazily loads Temml and renders inline and display math as MathML elements', async () => {
    const text = [
      'With $n$ options, a judge awards $n - 1$ points down to $0$.',
      '',
      '$$',
      '\\begin{pmatrix} a & b \\\\ c & d \\end{pmatrix}',
      '$$',
      '',
      'Costs $5 to $10 and `$n$` stays code.',
    ].join('\n');
    const view = mount(<Markdown text={text} />);
    try {
      for (let i = 0; i < 20 && view.el.querySelectorAll('math').length < 4; i++) await settle();
      const maths = [...view.el.querySelectorAll('math')];
      expect(maths.length).toBe(4);
      expect(maths.every((el) => el.namespaceURI === 'http://www.w3.org/1998/Math/MathML')).toBe(true);
      expect(view.el.querySelector('.ca-md-math-block math')?.getAttribute('display')).toBe('block');
      expect(view.el.querySelector('code.ca-ic')?.textContent).toBe('$n$');
      expect(view.el.textContent).toContain('Costs $5 to $10');
    } finally {
      view.unmount();
    }
  });
});
