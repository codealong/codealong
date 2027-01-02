import { describe, expect, it } from 'vitest';
import { BREAK, cellOf, isBreakLine, withBreaks } from './markdownHtml';

const para = (text: string) => ({ kind: 'para', text });
const list = (...items: unknown[][]) => ({ kind: 'list', ordered: false, items });

describe('a <br>', () => {
  it('is a line break however it’s closed, but in code and at either end', () => {
    expect(withBreaks('a<br>b<br/>c<BR />d')).toBe(['a', 'b', 'c', 'd'].join(BREAK));
    expect(withBreaks('<br>a<br><br>')).toBe('a');
    expect(withBreaks('the `<br>` tag')).toBe('the `<br>` tag');
  });

  it('is a gap when it’s all a line has', () => {
    expect(['<br>', '  <br/> <br>'].every(isBreakLine)).toBe(true);
    expect(['', 'a<br>', '`<br>`', '<br'].some(isBreakLine)).toBe(false);
  });
});

describe('a cell', () => {
  it('reads its lists, one in another, with the words around them', () => {
    expect(cellOf('<ul><li>a<br>b</li><li>c<ul><li>d</li></ul></li></ul>')).toEqual([list([para(`a${BREAK}b`)], [para('c'), list([para('d')])])]);
    expect(cellOf('Two: <ol> <li>a</li> <li>b</li> </ol> so far')).toEqual([para('Two:'), { kind: 'list', ordered: true, items: [[para('a')], [para('b')]] }, para('so far')]);
    // HTML lets an item go unclosed.
    expect(cellOf('<ul><li>a<li>b</ul>')).toEqual([list([para('a')], [para('b')])]);
  });

  it('draws a list as it’s being written', () => {
    for (const end of ['', '<', '</', '</l', '</li>', '</li><', '</li></ul']) expect(cellOf(`<ul><li>a${end}`)).toEqual([list([para('a')])]);
  });

  it('keeps as written what doesn’t read as a list, so no words go missing', () => {
    for (const text of ['use <li> here', 'the <ul>', '<ul>loose</ul>', '<ul><li>a</li>loose<li>b</li></ul>', '<ul><li>a</li></ol>', 'a</li>', '<ul><ul><li>a</li></ul></ul>', '<ul></ul>', '<ol start="3"><li>a</li></ol>', '`<ul><li>a</li></ul>`', 'Array<B>', '<ul><li>'.repeat(300)])
      expect(cellOf(text)).toBe(text);
  });
});
