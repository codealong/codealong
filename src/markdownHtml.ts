// The few HTML tags agents write in their Markdown for what Markdown has no way to say: a line
// break (`<br>`), and a list inside a table's cell (`<ul>`, `<ol>`, `<li>`), which GitHub draws
// too. They're read here into what ui/Markdown.tsx draws as its own elements, never put on the
// page as HTML. Any other tag, one with attributes, and a list that doesn't read as one are left as
// written, since what looks like a tag is as often a word (`Array<B>`, `<task-notification>`) and
// nothing an agent says may go missing. So is all of a code span, a tag written not to be one
// (`\<br>`), what a Codex directive holds, and all of a prompt of yours, which shows as you typed it.
//
// Of 81,000 replies of one Mac's Claude Code sessions in 30 days, 18 had a tag outside code: a
// `<br>` in 16 (five in a table's cells, most of the others alone on the last line), and a list in
// a cell in one (2027-01-01).

import { ATTRS } from './directives';

/** A line break in a block's text, as Markdown.tsx `inline` draws one: Unicode's own line
 *  separator, since a newline there is a prompt's, which the page breaks at as it's typed. */
export const BREAK = '\u{2028}';

/** What's whole as it's written, with no tag read in it: a code span, which ends at as many
 *  backticks as it starts with, or at one where Markdown.tsx `inline` ends it; an escaped `<`; and a
 *  directive among the words (directives.ts), whose prompt is sent as it's written. None starts with
 *  a `<`, as a tag does. */
const WHOLE = String.raw`(?<!\`)(\`+)(?!\`)[^]*?(?<!\`)\1(?!\`)|\`[^\`]+\`|\\<|:codex-[\w-]+(?:\[[^\]]*\])?${ATTRS}`;
/** A `<br>`, or what's whole. */
const BR = new RegExp(String.raw`${WHOLE}|<br\s*/?>`, 'gi');
const ONLY_BR = /^\s*(?:<br\s*\/?>\s*)+$/i;
/** A list's tag (whether it closes, and which it is), or what's whole. */
const LIST_TAG = new RegExp(String.raw`${WHOLE}|<(?<closes>/?)(?<tag>ul|ol|li)\s*>`, 'gi');
/** Any of the tags read here, or what's whole. */
const READ_TAG = new RegExp(String.raw`${WHOLE}|</?(?:br|ul|ol|li)\s*/?>`, 'gi');
/** How many lists one in another are read in a cell. One further in leaves the cell as written. */
const DEEP = 8;
/** One of those tags at the end of a cell that's still being written. */
const UNFINISHED_TAG = /<\/?(?:u|ul|o|ol|l|li|br)?\s*\/?$/i;

/** Text with each tag in it as `as` has it, and what's whole as it is. */
const swapped = (text: string, tags: RegExp, as: string): string => text.replace(tags, (m) => (m.startsWith('<') ? as : m));

/** A reply's words with each `<br>` in them a line break, but for one at either end, which parts
 *  them from nothing. */
export const withBreaks = (text: string): string => swapped(text, BR, BREAK).trim();

/** Words for a line, with a space for each tag that would be read. */
export const withoutTags = (text: string): string => swapped(text, READ_TAG, ' ');

/** A line of nothing but `<br>`, which is a gap between paragraphs as a blank line is. */
export const isBreakLine = (line: string): boolean => ONLY_BR.test(line);

/** What a table's cell with a list in it holds, in Markdown.tsx's blocks. */
export type CellBlock = { kind: 'para'; text: string } | CellList;
type CellList = { kind: 'list'; ordered: boolean; items: CellBlock[][] };

/** A reply's table cell: its words with their line breaks, or its blocks when it has a list. */
export const cellOf = (cell: string): string | CellBlock[] => listsIn(cell) ?? withBreaks(cell);

/** A cell's lists and the words around them, or null when it has none, or its tags don't make one
 *  (`use <li> here`, words between two items). One that's never closed is a list all the same: a
 *  reply shows as it's written. */
function listsIn(cell: string): CellBlock[] | null {
  const out: CellBlock[] = [];
  /** The lists open where it's read to, the innermost last, and whether an item of each is. */
  const open: { list: CellList; item: boolean }[] = [];
  /** Where words go: the open item, or the cell outside any list. Null between two items. */
  const place = (): CellBlock[] | null => {
    const top = open.at(-1);
    return !top ? out : top.item ? top.list.items[top.list.items.length - 1] : null;
  };
  const say = (words: string): boolean => {
    const text = withBreaks(words);
    if (!text) return true;
    return !!place()?.push({ kind: 'para', text });
  };
  const tag = (closes: boolean, name: string): boolean => {
    const top = open.at(-1);
    if (name === 'li') {
      if (!top || (closes && !top.item)) return false;
      if (!closes) top.list.items.push([]);
      top.item = !closes;
      return true;
    }
    const ordered = name === 'ol';
    if (closes) {
      open.pop();
      return !!top && top.list.ordered === ordered && top.list.items.length > 0;
    }
    const at = place();
    if (!at || open.length === DEEP) return false;
    const list: CellList = { kind: 'list', ordered, items: [] };
    at.push(list);
    open.push({ list, item: false });
    return true;
  };
  let from = 0;
  let found = false;
  for (const m of cell.matchAll(LIST_TAG)) {
    const { closes, tag: name } = m.groups!;
    if (name == null) continue;
    found = true;
    if (!say(cell.slice(from, m.index)) || !tag(closes === '/', name.toLowerCase())) return null;
    from = m.index + m[0].length;
  }
  if (!found) return null;
  const rest = cell.slice(from);
  return say(open.length ? rest.replace(UNFINISHED_TAG, '') : rest) && open.every((o) => o.list.items.length > 0) ? out : null;
}
