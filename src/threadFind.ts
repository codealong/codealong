// A session's conversation for the window's find (ui/WindowFind.tsx, ui/ThreadFind.tsx): how
// often the pages read but not laid out yet say what's found. What's laid out is searched as it
// reads on the page; a page further back is counted from its items, as near as plain text gets to
// how they show, so the count covers the whole conversation and the way back knows which page to
// bring in.

import { plainDirectives } from './directives';
import { BOLD, BOLD_UNDER, ITALIC } from './emphasis';
import { callLine, fileLine } from './callLine';
import { MATH_DISPLAY_INLINE, MATH_DOLLAR, MATH_PAREN } from './math';
import { plainReview } from './reviewReply';
import type { TranscriptItem } from './types';
import { countIn, findPattern, says } from './windowFind';

/** What the window's find looks for in a session a search found by what was said in it, from
 *  `line`, the line it was found by, and the words typed (quick.ts `queryWords`): the words as
 *  typed when the line has them in that order, else the longest of them the line has, else the
 *  longest. The search finds a session with its words anywhere in what was said, but the find
 *  matches them only together. */
export function findFor(line: string, words: string[]): string {
  if (words.length === 0) return '';
  const phrase = words.join(' ');
  const pattern = findPattern(phrase);
  if (pattern && says(pattern, line)) return phrase;
  const longest = [...words].sort((a, b) => b.length - a.length);
  const lower = line.toLowerCase();
  return longest.find((w) => lower.includes(w)) ?? longest[0];
}

/** Code, math, then bold and italics, as Markdown.tsx reads them: what each holds is its one group. */
const MARKS = new RegExp(String.raw`\`([^\`]+)\`|${MATH_DISPLAY_INLINE}|${MATH_PAREN}|${MATH_DOLLAR}|${BOLD}|${BOLD_UNDER}|${ITALIC}`, 'g');

/** Text without the marks for code, math, bold and italics, read inside one another as
 *  Markdown.tsx `inline` reads them, code and math kept as written without their delimiters. */
const unmarked = (text: string): string =>
  text.replace(
    MARKS,
    (full, code?: string, mathD?: string, mathP?: string, mathI?: string, bold?: string, under?: string, italic?: string) => {
      if (code != null) return code;
      const math = mathD ?? mathP ?? mathI;
      if (math != null) return math.trim() || full;
      return unmarked(bold ?? under ?? italic ?? '');
    },
  );

/** A code span, which holds what looks like a link (`handlers[key](event)`) as it's written. */
const CODE_SPAN = '(`[^`]+`)';
const IMAGE_OUTSIDE_CODE = new RegExp(String.raw`${CODE_SPAN}|!\[[^\]]*\]\([^)]*\)`, 'g');
const LINK_OUTSIDE_CODE = new RegExp(String.raw`${CODE_SPAN}|\[([^\]]*)\]\([^)]*\)`, 'g');
/** A line that opens a fenced block, as Markdown.tsx `blocks` reads one: three backticks or more. */
const FENCE_OPENS = /^\s*(`{3,})/;

/** Markdown's fenced blocks and the words around them, as Markdown.tsx `blocks` reads them: a
 *  block runs from its fence to a line of as many backticks or more, or to the text's end, and
 *  holds its lines as written (`code`), without its fences. No words around a block, no part. */
export function fencedParts(markdown: string): { code: boolean; text: string }[] {
  const parts: { code: boolean; text: string }[] = [];
  const lines = markdown.split('\n');
  let words: string[] = [];
  const said = () => {
    if (words.length > 0) parts.push({ code: false, text: words.join('\n') });
    words = [];
  };
  let i = 0;
  while (i < lines.length) {
    const fence = FENCE_OPENS.exec(lines[i++]);
    if (!fence) {
      words.push(lines[i - 1]);
      continue;
    }
    said();
    const close = new RegExp(`^\\s*\`{${fence[1].length},}\\s*$`);
    const from = i;
    while (i < lines.length && !close.test(lines[i])) i++;
    parts.push({ code: true, text: lines.slice(from, i++).join('\n') });
  }
  said();
  return parts;
}

/** Words around code blocks as they read: images gone, links as their words, the marks for code,
 *  math, emphasis and headings left out. */
const plainWords = (markdown: string): string =>
  unmarked(
    markdown
      .replace(IMAGE_OUTSIDE_CODE, (_, code?: string) => code ?? ' ')
      .replace(LINK_OUTSIDE_CODE, (_, code?: string, words?: string) => code ?? words ?? '')
      .replace(/^\s*(?:\$\$|\\\[|\\\])\s*$/gm, '')
      .replace(/^ {0,3}(#{1,6}|>+)\s+/gm, ''),
  );

/** Markdown as it reads once laid out, near enough: images gone, links as their words, and the
 *  marks for code, math, emphasis and headings left out where they're drawn, so a glob written
 *  without them (`apps/*`, `__tests__`) is found as it shows. A fenced block's lines are as
 *  written (`fencedParts`), so a fence's backticks never pair with a code span in the words. */
export function plainOf(markdown: string): string {
  return fencedParts(markdown)
    .map((p) => (p.code ? p.text : plainWords(p.text)))
    .join('\n');
}

/** What an item shows, as plain text: your prompt (a command you ran with `!` as you typed it), a
 *  reply, another session's message, a note, a tool call's line. A call's output shows only once it's opened, so it isn't
 *  counted, nor is a result, which shows under its call, but for your answers to the questions a
 *  call asked, which show as a message of yours (`answersShown`). A call's `result`, where it's an
 *  item of its own, says what went wrong with it, which its line shows. */
export function shownText(it: TranscriptItem, result?: TranscriptItem): string {
  switch (it.kind) {
    // A reply's Codex directives are drawn (Markdown.tsx), as another session's message's and a
    // prompt's are; Codealong's aren't.
    case 'you':
      return it.input != null ? `! ${it.input}` : plainOf(plainDirectives(it.text));
    case 'agent':
    case 'peer':
      return plainOf(plainDirectives(plainReview(it.text)));
    case 'codealong':
      return plainOf(it.text);
    // A call that presented files shows them in its line's place, by what it said of them and
    // their names (ui/ThreadRows.tsx `presentsFiles`).
    case 'tool':
      return it.sent && !it.failed ? [it.sent.caption, ...it.sent.files.map((f) => /[^/]*\/?$/.exec(f)![0].replace(/\/$/, '') || f)].filter(Boolean).join('\n') : lineOf(it, result);
    case 'note':
      return it.text;
    case 'result':
      return answersShown(it).join('\n');
    default:
      return '';
  }
}

/** A call's line as it shows (callLine.ts), without a code span's marks, naming the file the call
 *  worked on as it's called, where its label doesn't name it (filePaths.ts `fileInLine`). */
function lineOf(it: TranscriptItem, result?: TranscriptItem): string {
  const plain = (s: string) => s.replace(/`/g, '');
  if (!it.file) {
    const { words, command, wrong, about } = callLine(it, result);
    const after = wrong ?? command;
    return plain(words) + (about && after ? ' ' : '') + (after ?? '');
  }
  const { before, name, after } = fileLine(it, it.file);
  return plain(before) + name + plain(after);
}

/** Your answers to a call's questions as they show (ui/SessionThread.tsx `YourAnswers`): each
 *  what you picked or wrote, as `answeredOf` (ui/QuestionList.tsx) puts it, with a code span's
 *  marks left out as `Rich` draws it and nothing else. */
function answersShown(it: TranscriptItem): string[] {
  return Object.values(it.answers ?? {})
    .filter((a) => a.length)
    .map((a) => a.join(', ').replace(/`/g, ''));
}

/** How many times a page's items say it. Your answers to questions are each laid out apart, so a
 *  match never runs from one into the next. A result paired with a command you ran (`you` with
 *  `input`) shows its output and status openly (`RanCommand`), so both are counted here too. */
export function pageHits(pattern: RegExp, items: TranscriptItem[]): number {
  const results = new Map(items.filter((it) => it.kind === 'result' && it.id).map((it) => [it.id!, it]));
  const ranIds = new Set(items.filter((it) => it.kind === 'you' && it.input != null && it.id).map((it) => it.id!));
  return items.reduce((n, it) => {
    const texts = it.kind === 'result' ? (it.id && ranIds.has(it.id) ? [it.output ?? '', it.text] : answersShown(it)) : [shownText(it, it.id ? results.get(it.id) : undefined)];
    return n + texts.reduce((m, text) => m + countIn(pattern, text), 0);
  }, 0);
}

/** Pages read back from the conversation's start in view, as a chain: from `before` (where what's
 *  shown begins), each page read at a cursor leads to the one at its own `before`. The ones read
 *  so far, nearest first, and whether the chain reaches the session's start. */
export function chainFrom<P extends { before: number | null }>(before: number | null, read: ReadonlyMap<number, P>): { pages: { at: number; page: P }[]; whole: boolean } {
  const pages: { at: number; page: P }[] = [];
  let at = before;
  while (at != null) {
    const page = read.get(at);
    if (!page) return { pages, whole: false };
    pages.push({ at, page });
    at = page.before;
  }
  return { pages, whole: true };
}

/** Where the pages laid out begin, in which read of which conversation. */
export interface Began {
  key: string;
  read: number;
  before: number | null;
}

/** Whether pages further back were laid out since `was`: not a first page coming in, nor another
 *  read of it or another conversation, whose pages begin where they do. */
export function wentBack(was: Began, now: Began): boolean {
  return was.key === now.key && was.read === now.read && was.before !== null && was.before !== now.before;
}
