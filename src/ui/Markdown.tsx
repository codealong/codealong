// Just enough Markdown for what agents write back: headings, lists, quotes, fenced code, tables,
// LaTeX math (math.ts, rendered as native MathML via Temml), and **bold**, *italics*, `code` and
// [links](url) inside lines. Your prompts are drawn with it too,
// kept as you typed them (`written`): their line breaks and indentation stay, and a glob written
// without backticks isn't read as italics (emphasis.ts). Built as React elements, never as
// HTML, so nothing in a transcript can put markup on the page; of the HTML agents write, a `<br>`
// and a list in a table's cell are read as what they're for (markdownHtml.ts), and the rest shows
// as written. Web links, written as links or bare,
// open in the browser; a file or an image Codealong keeps (`[name](files/…)`, `![image](images/…)`,
// as a message sent with attachments refers to them) shows as a chip that opens it, or the image
// in place, on lines of its own (`paragraph`); any other image as a photo and its link, since the
// window doesn't fetch web images; any other link shows as its text. A path written as code, a full
// one or one from the folder its session works in, opens in the file preview on a click once its
// machine has said it's there (`PathCode`, filePaths.ts), as a link to a file does, and a
// right-click on it, or on any file shown, offers your editor and the Finder too. A link to a GitHub PR is the PR's
// (PrLink.tsx): a bare one reads `name#123`, hovering it shows the PR and its sessions, and a
// click shows the PR in Codealong. A link to a session or a todo (`codealong://session/<key>`,
// codealongLinks.ts) is the session's or the todo's (SessionLink.tsx): a bare one reads as its
// title, and a session's key or a todo's id written as code is one too, as written. A tool's
// output isn't Markdown, but the web links in it open the same way (`linked`), a PR's keeping
// its words as written. A fenced block whose fence names a language is in that language's colors
// (syntax.ts), as a PR's files are (`Fenced`).
// The directives Codex's app draws (directives.ts) are drawn as it draws them, near enough: a
// writing block as a card with Copy, a code comment as a card, a follow-up it offers as a button
// that puts its prompt in the session's box, a file it cites as the file, which a click opens
// (`FileLink`), a mark where it answers an annotation as a small tag. Another `:::name` block
// is a card of the same kind. A directive alone on its line is a quiet line of what happened
// (`Leaves`): its steps in git as one row naming the branch and the PR, an automation run's inbox
// item, a chat it started as a link to it, what it did in the browser, and one it isn't known to
// write by its name; other directives stay as they're written.
// A review an agent wrote for Codealong is a card of its verdict and its comments (reviewReply.ts,
// `Review`), not the JSON it was asked for.

import { createContext, Fragment, isValidElement, memo, useContext, useMemo, useState, type ReactNode } from 'react';
import { openUrl } from '../api';
import { BARE_SOURCE, codealongLinkOf, codealongNameOf, type CodealongLink } from '../codealongLinks';
import { localFileAt, localImagePath, pathIn, relativeAt, relativeIn, relativeImagePath, type PathAt } from '../filePaths';
import { showLinkMenu } from '../menus';
import { annotationWords, ATTRS, attrsOf, cardAt, cardFields, cardKind, leafShown, leavesAt, opensCard, opensLeaf, tonesOf, toneLabel, type Card, type Leaf } from '../directives';
import { BOLD, BOLD_UNDER, ITALIC } from '../emphasis';
import { tildePath } from '../format';
import { BREAK, cellOf, isBreakLine, withBreaks, type CellBlock } from '../markdownHtml';
import { MATH_DISPLAY_INLINE, MATH_DOLLAR, MATH_PAREN, mathBlockAt, opensMathBlock, useMath, type MathBlock } from '../math';
import { splitPath } from '../prFiles';
import { prLabel, prRefOf } from '../prLinks';
import { commentsIn, commentsSaid, QUESTIONS_FENCE, questionsIn, REVIEW_FENCE, VERDICTS, verdictOf, withLead, type SuggestedAnswer, type Verdict } from '../reviewReply';
import { isHash } from '../repoRefs';
import { fenceNamesLanguage, useSyntax, type Run, type Syntax } from '../syntax';
import { isKeptFile, keptImageOf } from '../todos';
import type { LineComment } from '../types';
import { CodeBlock, CopyButton } from './CopyButton';
import { FileChip, ImagesFrom, KeptImage } from './DescriptionEditor';
import { FileWhy, useNamedFileActions } from './fileActions';
import { useNamedFile } from './filePreview/filesHere';
import { LocalImage } from './LocalImage';
import { PrLink } from './PrLink';
import { Button, cx, Icon, Seg } from './primitives';
import { CommitRef, withRefs } from './RepoRefs';
import { BotLink, ScheduleLink, SessionLink, TodoLink } from './SessionLink';

export { FileWhy } from './fileActions';

const WEB = /^https?:\/\//i;
/** A bare web link in text, without the punctuation that ends a sentence around it. */
const BARE = /https?:\/\/[^\s<>()`]+[^\s<>()`.,;:!?'"*_]/g;

/** A bare link in a reply's text: a web link, or one of Codealong's to a session or a todo. */
const BARE_OR_OWN = new RegExp(`${BARE.source}|${BARE_SOURCE}`, 'g');

/** A web link in a tool's output, which is as often JSON as prose: it ends at a quote or a
 *  backslash too. */
const IN_OUTPUT = /https?:\/\/[^\s<>()`"'\\]+[^\s<>()`"'\\.,;:!?*_]/g;

/** A link to a session, todo, schedule, or bot, as SessionLink.tsx draws one. `words` left out,
 *  it reads as the entity's title/name; `unknown` is what shows where the window knows no such
 *  entity, and `plain` keeps the words as they are, with nothing ahead of them. */
function OwnLink({ to, words, unknown, plain }: { to: CodealongLink; words?: ReactNode; unknown: ReactNode; plain?: boolean }) {
  if (to.kind === 'session') {
    return (
      <SessionLink name={to.name} unknown={unknown} plain={plain}>
        {words}
      </SessionLink>
    );
  }
  if (to.kind === 'todo') {
    return (
      <TodoLink id={to.id} unknown={unknown} plain={plain}>
        {words}
      </TodoLink>
    );
  }
  if (to.kind === 'schedule') {
    return (
      <ScheduleLink id={to.id} unknown={unknown} plain={plain}>
        {words}
      </ScheduleLink>
    );
  }
  return (
    <BotLink name={to.name} unknown={unknown} plain={plain}>
      {words}
    </BotLink>
  );
}

/** A web link that opens in the browser, never in the app's own window, but for a PR's, which
 *  shows in Codealong (PrLink.tsx). A bare one (`children` left out) reads as its URL, or a PR's as
 *  GitHub shortens it; `plain` keeps a PR's as it is. A right-click offers each of Chrome's
 *  profiles and the link copied (menus.ts `linkMenu`), and says beside it what went wrong. */
export function Link({ url, children, plain }: { url: string; children?: ReactNode; plain?: boolean }) {
  const [why, setWhy] = useState<string | null>(null);
  const pr = prRefOf(url);
  if (pr) {
    return (
      <PrLink url={url} pr={pr} plain={plain}>
        {children ?? (plain ? url : prLabel(pr))}
      </PrLink>
    );
  }
  return (
    <>
      <a
        className="ca-md-a"
        href={url}
        title={url}
        onClick={(e) => {
          e.preventDefault();
          e.stopPropagation();
          void openUrl(url);
        }}
        onContextMenu={(e) => {
          e.preventDefault();
          e.stopPropagation();
          setWhy(null);
          // A copied link needs no word; one that couldn't be copied says so with the rest.
          showLinkMenu(url, { error: setWhy, info: () => {} });
        }}
      >
        {children ?? url}
      </a>
      <FileWhy why={why} />
    </>
  );
}

/** Plain text with its bare links made links: web links, and in a reply's text Codealong's own to
 *  a session or a todo, and the PRs and commits it names by number and hash (RepoRefs.tsx), read
 *  with what was written `before` it in its line. */
function bare(text: string, key: number, output = false, before = ''): ReactNode[] {
  const out: ReactNode[] = [];
  let last = 0;
  const words = (from: number, to?: number) => {
    const said = text.slice(from, to);
    if (output) out.push(said);
    else out.push(...withRefs(said, `${key}-${from}`, before + text.slice(0, from)));
  };
  for (const m of text.matchAll(output ? IN_OUTPUT : BARE_OR_OWN)) {
    if (m.index > last) words(last, m.index);
    const own = output ? null : codealongLinkOf(m[0]);
    out.push(own ? <OwnLink key={`${key}-${m.index}`} to={own} unknown={m[0]} /> : <Link key={`${key}-${m.index}`} url={m[0]} plain={output} />);
    last = m.index + m[0].length;
  }
  if (last < text.length) words(last);
  return out;
}

/** A tool's output as it was written, every character of it, with its web links made links. */
export function linked(text: string): ReactNode[] {
  return bare(text, 0, true);
}

type Block =
  | { kind: 'heading'; level: number; text: string }
  | { kind: 'para'; text: string }
  /** Each item is what's written in it: its first line's paragraph, then whatever is indented
   *  under it (a list nested in it, a paragraph, a code block). `start`: an ordered list's first
   *  number, when it isn't 1. */
  | { kind: 'list'; ordered: boolean; items: Block[][]; start?: number }
  | { kind: 'quote'; text: string }
  /** `shell`: a finished block of shell commands, which can run in a new terminal for the
   *  session. `session`: one written for the session's own shell, led by `!` as Claude Code's box
   *  takes one (bash mode), which runs as the box runs it (CopyButton.tsx). `bare`: a finished block
   *  with no language, which runs as shell if each of its lines starts with a command
   *  (RunButton.tsx `isCommandBlock`). `lang`: its fence's first word, lower case (```ts), which
   *  says what colors it's in once it's `closed` (a reply streaming in hasn't closed its last). */
  | { kind: 'code'; text: string; lang: string; closed: boolean; shell: boolean; session: boolean; bare: boolean }
  | { kind: 'table'; align: Align[]; head: Cell[]; rows: Cell[][] }
  | { kind: 'rule' }
  /** A block a directive wraps (`:::name{…}` … `:::`): Codex's writing block, a finished piece of
   *  writing to use elsewhere (an email, a message, a document), or another's. One still being
   *  written has no `:::` yet and holds the rest. */
  | ({ kind: 'card' } & Card)
  /** Directives alone on their lines that show as one (directives.ts `leavesAt`): a comment Codex
   *  attached to lines of a file (`::code-comment{…}`), its steps in git, an inbox item… */
  | { kind: 'leaves'; leaves: Leaf[] }
  /** A slide carousel (````carousel … <!-- slide --> … ````), as Antigravity artifacts write one. */
  | { kind: 'carousel'; slides: string[] }
  /** A review an agent wrote for Codealong (reviewReply.ts): its comments on lines, and the
   *  verdict it ends on, once it's written. */
  | { kind: 'review'; comments: LineComment[]; verdict: Verdict | null }
  | { kind: 'asked'; questions: SuggestedAnswer[] }
  /** A standalone display math block (`$$ … $$` or `\[ … \]`, math.ts). */
  | ({ kind: 'math' } & MathBlock);

type Align = 'left' | 'center' | 'right' | null;
/** A table's cell: its words, or its blocks when it has a list in it (markdownHtml.ts). */
type Cell = string | CellBlock[];

const ITEM = /^\s*(?:[-*+]|(\d+)[.)])\s+(.*)$/;
/** A fence's languages for shell commands. A console session isn't one: it holds prompts and
 *  output. A block with no language is as often output or a path as a command, so it's shell
 *  when it starts with `!` (a command for the session's own shell, as agents write one for you to
 *  run there) or when each of its lines starts with a command this Mac has. */
const SHELLS = new Set(['bash', 'sh', 'zsh', 'fish', 'ksh', 'shell']);
/** A table's delimiter row, under its header: `| --- | :-: |`. */
const DELIM = /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/;

/** A table row's cells: split on pipes that aren't escaped or inside `code`. */
function cells(line: string): string[] {
  const out: string[] = [];
  let cell = '';
  let tick = false;
  const s = line.trim().replace(/^\|/, '').replace(/(?<!\\)\|$/, '');
  for (let i = 0; i < s.length; i++) {
    const c = s[i];
    if (c === '\\' && s[i + 1] === '|') {
      cell += '|';
      i++;
    } else if (c === '`') {
      tick = !tick;
      cell += c;
    } else if (c === '|' && !tick) {
      out.push(cell.trim());
      cell = '';
    } else cell += c;
  }
  out.push(cell.trim());
  return out;
}

/** How far a line is indented, in characters. */
const indentOf = (line: string) => line.length - line.trimStart().length;

/** A list item's lines as Markdown of their own: its first line, then the lines under it with the
 *  indentation they share taken off, so a list nested in it reads as a list. */
function dedent(body: string[]): string {
  const [first, ...rest] = body;
  const cut = Math.min(...rest.filter((l) => l.trim()).map(indentOf));
  return [first, ...rest.map((l) => (l.trim() ? l.slice(cut) : ''))].join('\n');
}

/** Whether a table starts at line i: a row with a pipe, then a delimiter row with as many cells. */
const tableAt = (lines: string[], i: number) =>
  lines[i].includes('|') && i + 1 < lines.length && DELIM.test(lines[i + 1]) && cells(lines[i]).length === cells(lines[i + 1]).length;

/** The table that starts at line i (`tableAt`), each cell as `cell` reads it, and the line after it. */
function tableFrom(lines: string[], i: number, cell: (text: string) => Cell): { block: Block; next: number } {
  const head = cells(lines[i]);
  const delims = cells(lines[i + 1]);
  const align = head.map((_, j): Align => {
    const d = delims[j] ?? '';
    return d.startsWith(':') ? (d.endsWith(':') ? 'center' : 'left') : d.endsWith(':') ? 'right' : null;
  });
  const rows: Cell[][] = [];
  let next = i + 2;
  while (next < lines.length && lines[next].trim() && lines[next].includes('|')) {
    const r = cells(lines[next++]);
    // Rows pad or trim to the header's width, as GitHub's do.
    rows.push(head.map((_, j) => cell(r[j] ?? '')));
  }
  return { block: { kind: 'table', align, head: head.map(cell), rows }, next };
}

/** `written`: a prompt's, kept as it was typed (`Markdown`'s `written`): a paragraph's or a quote's
 *  lines stay lines, each with its indentation, where an agent's reply joins them into one, and a
 *  tag in it is what you typed, where a reply's `<br>` is a line break. */
export function blocks(src: string, written = false): Block[] {
  const out: Block[] = [];
  const said = (text: string) => (written ? text : withBreaks(text));
  const join = (body: string[]) => said(body.join(written ? '\n' : ' '));
  const cell = (text: string): Cell => (written ? text : cellOf(text));
  const blank = (line: string) => !line.trim() || (!written && isBreakLine(line));
  const lines = src.replace(/\r\n?/g, '\n').split('\n');
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (blank(line)) {
      i++;
      continue;
    }
    const fence = /^(\s*)(`{3,})(.*)$/.exec(line);
    if (fence) {
      // A fence in a list is indented with the list, and so are the lines inside it.
      const indent = fence[1].length;
      const ticks = fence[2].length;
      const lang = fence[3].trim().split(/\s+/)[0].toLowerCase();
      const close = new RegExp(`^\\s*\`{${ticks},}\\s*$`);
      const body: string[] = [];
      i++;
      while (i < lines.length && !close.test(lines[i])) body.push(lines[i++].replace(/^ +/, (sp) => sp.slice(indent)));
      // A block still being written (a reply as it streams) has no closing fence yet.
      const closed = i < lines.length;
      i++;
      const text = body.join('\n');
      if (closed && lang === 'carousel') {
        const slides = text
          .split(/^\s*<!--\s*slide\s*-->\s*$/m)
          .map((s) => s.trim())
          .filter(Boolean);
        if (slides.length > 0) {
          out.push({ kind: 'carousel', slides });
          continue;
        }
      }
      // Not in a prompt, which shows as it was typed: one can quote a review whole, for an agent to
      // check.
      const review = closed && !written ? reviewBlock(lang, text) : null;
      if (review) {
        out.push(review);
        continue;
      }
      const session = closed && (lang === '' || SHELLS.has(lang)) && text.trimStart().startsWith('!');
      out.push({ kind: 'code', text, lang, closed, shell: (closed && SHELLS.has(lang)) || session, session, bare: closed && lang === '' && !session });
      continue;
    }
    const math = mathBlockAt(lines, i);
    if (math) {
      out.push({ kind: 'math', text: math.text, closed: math.closed, raw: math.raw });
      i = math.next;
      continue;
    }
    const card = cardAt(lines, i);
    if (card) {
      out.push({ kind: 'card', ...card.card });
      i = card.next;
      continue;
    }
    const leaves = leavesAt(lines, i);
    if (leaves) {
      out.push({ kind: 'leaves', leaves: leaves.leaves });
      i = leaves.next;
      continue;
    }
    const h = /^(#{1,6})\s+(.*)$/.exec(line);
    if (h) {
      out.push({ kind: 'heading', level: h[1].length, text: said(h[2]) });
      i++;
      continue;
    }
    if (/^\s*([-*_])(\s*\1){2,}\s*$/.test(line)) {
      out.push({ kind: 'rule' });
      i++;
      continue;
    }
    if (tableAt(lines, i)) {
      const table = tableFrom(lines, i, cell);
      out.push(table.block);
      i = table.next;
      continue;
    }
    const item = ITEM.exec(line);
    if (item) {
      const ordered = !!item[1];
      const at = indentOf(line);
      const items: Block[][] = [];
      while (i < lines.length) {
        const m = ITEM.exec(lines[i]);
        if (!m || indentOf(lines[i]) !== at || !!m[1] !== ordered) break;
        // An item holds the lines indented further than its marker, blank lines between them
        // included: a wrapped line, a list nested in it, a paragraph or a code block under it.
        const body = [m[2]];
        i++;
        let fenceTicks = 0;
        while (i < lines.length) {
          // Inside a code block every line is the block's, however far it's indented.
          if (fenceTicks > 0 || (lines[i].trim() && indentOf(lines[i]) > at)) {
            const fm = /^\s*(`{3,})(.*)$/.exec(lines[i]);
            if (fm) {
              if (fenceTicks === 0) fenceTicks = fm[1].length;
              else if (fm[1].length >= fenceTicks && !fm[2].trim()) fenceTicks = 0;
            }
            body.push(lines[i++]);
            continue;
          }
          if (lines[i].trim()) break;
          const next = lines.slice(i).findIndex((l) => l.trim() !== '');
          if (next < 0 || indentOf(lines[i + next]) <= at) break;
          body.push(...lines.slice(i, i + next));
          i += next;
        }
        items.push(blocks(dedent(body), written));
        // A blank line between items keeps them in one list.
        const next = lines.slice(i).findIndex((l) => l.trim() !== '');
        const sibling = next >= 0 ? ITEM.exec(lines[i + next]) : null;
        if (next > 0 && sibling && indentOf(lines[i + next]) === at && !!sibling[1] === ordered) i += next;
      }
      const start = Number(item[1]);
      out.push(ordered && start !== 1 ? { kind: 'list', ordered, items, start } : { kind: 'list', ordered, items });
      continue;
    }
    if (/^\s*>/.test(line)) {
      const body: string[] = [];
      while (i < lines.length && /^\s*>/.test(lines[i])) body.push(lines[i++].replace(/^\s*>\s?/, ''));
      out.push({ kind: 'quote', text: join(body) });
      continue;
    }
    const body: string[] = [];
    while (i < lines.length && !blank(lines[i]) && !/^(#{1,6})\s|^\s*```|^\s*>/.test(lines[i]) && !ITEM.exec(lines[i]) && !tableAt(lines, i) && !opensMathBlock(lines[i]) && !opensCard(lines[i]) && !opensLeaf(lines[i])) {
      const line = lines[i++];
      body.push(written ? line.trimEnd() : line.trim());
    }
    out.push({ kind: 'para', text: join(body) });
  }
  return out;
}

/** Unwraps a CommonMark `<…>` link destination so angle-bracket paths and URLs resolve cleanly. */
function linkTarget(raw: string): string {
  return raw.startsWith('<') && raw.endsWith('>') ? raw.slice(1, -1) : raw;
}

/** A line's inline marks, each its own group: code, math (display, paren, dollar), bold, a link
 *  (words, then where), a bare link in angle brackets, a Codex follow-up (label, then attributes),
 *  a file Codex cites, a mark where it answers an annotation, italics, an image (words, then
 *  where), a line break. */
const INLINE = String.raw`\`([^\`]+)\`|${MATH_DISPLAY_INLINE}|${MATH_PAREN}|${MATH_DOLLAR}|${BOLD}|${BOLD_UNDER}|\[([^\]]+)\]\((<[^>\n]+>|(?:[^()\s\n]|\([^()\s\n]*\))+)(?:\s+(?:"(?:\\.|[^"\n])*"|'(?:\\.|[^'\n])*'))?\s*\)|<(https?:\/\/[^\s>]+)>|(?<![\w:]):codex-followup\[([^\]]*)\]${ATTRS}|(?<![\w:]):codex-file-citation${ATTRS}|(?<![\w:]):codex-annotation${ATTRS}|${ITALIC}|!\[([^\]\n]*)\]\(([^)\n]+)\)|(${BREAK})`;

/** A line's inline marks as elements: code first, so nothing inside backticks is read as a mark;
 *  math next, so asterisks, underscores or brackets inside a formula aren't read as emphasis or a
 *  link. Inside a link (`links` false) nothing more becomes a link, since links can't nest. Codex's
 *  follow-ups (`:codex-followup[label]{prompt="…"}`) and the files it cites
 *  (`:codex-file-citation{path="…"}`) are drawn as theirs. `before`: what was written ahead of it in
 *  its line, for one inside another's marks. */
export function inline(text: string, links = true, before = ''): ReactNode[] {
  const out: ReactNode[] = [];
  const re = new RegExp(INLINE, 'g');
  let last = 0;
  let m: RegExpExecArray | null;
  let n = 0;
  while ((m = re.exec(text))) {
    if (m.index > last) out.push(...(links ? bare(text.slice(last, m.index), n++, false, before + text.slice(0, last)) : [text.slice(last, m.index)]));
    if (m[1] != null) {
      const named = links ? codealongNameOf(m[1]) : null;
      const at = links && !named ? (pathIn(m[1]) ?? relativeIn(m[1])) : null;
      if (at) out.push(<PathCode key={n++} code={m[1]} at={at} />);
      else if (named) out.push(<OwnLink key={n++} to={named} words={<code className="ca-ic ca-ic-path">{m[1]}</code>} unknown={<code className="ca-ic">{m[1]}</code>} plain />);
      else if (links && isHash(m[1])) out.push(<CommitRef key={n++} sha={m[1]} code />);
      else out.push(<code key={n++} className="ca-ic">{m[1]}</code>);
    } else if (m[2] != null || m[3] != null || m[4] != null) {
      const expr = (m[2] ?? m[3] ?? m[4]).trim();
      if (!expr) out.push(m[0]);
      else out.push(<MathInline key={n++} expr={expr} raw={m[0]} display={m[2] != null} />);
    } else if (m[5] != null || m[6] != null) out.push(<strong key={n++}>{inline(m[5] ?? m[6], links, before + text.slice(0, m.index))}</strong>);
    else if (m[7] != null) {
      const target = linkTarget(m[8]);
      const own = links ? codealongLinkOf(target) : null;
      const fileAt = links && !own ? (localFileAt(target) ?? relativeAt(target)) : null;
      out.push(
        links && WEB.test(target) ? (
          <Link key={n++} url={target}>
            {inline(m[7], false)}
          </Link>
        ) : own ? (
          <OwnLink key={n++} to={own} words={inline(m[7], false)} unknown={inline(m[7], links)} />
        ) : links && isKeptFile(target) ? (
          <FileChip key={n++} name={m[7]} path={target} />
        ) : fileAt ? (
          <FileHref key={n++} at={fileAt} words={inline(m[7], links)}>
            {inline(m[7], false)}
          </FileHref>
        ) : (
          <Fragment key={n++}>{inline(m[7], links)}</Fragment>
        ),
      );
    } else if (m[9] != null) out.push(links ? <Link key={n++} url={m[9]} /> : m[9]);
    else if (m[10] != null) out.push(<FollowUp key={n++} label={m[10]} prompt={attrsOf(m[11]).prompt ?? ''} />);
    else if (m[12] != null) out.push(<FileLink key={n++} path={attrsOf(m[12]).path ?? ''} opens={links} />);
    else if (m[13] != null) out.push(<span key={n++} className="ca-md-mark">{annotationWords(attrsOf(m[13]))}</span>);
    else if (m[14] != null) out.push(<em key={n++}>{inline(m[14], links, before + text.slice(0, m.index))}</em>);
    else if (m[17] != null) out.push(<br key={n++} />);
    else {
      // Kept images and local image paths (`![alt](/abs/path.png)` or `file:///…`) show in place.
      // Any other is a photo, then its link: the window doesn't fetch a web image (its CSP lets in
      // only Codealong's own and GitHub's), so a click opens it in the browser. With no words, it
      // still has some to click.
      const kept = keptImageOf(m[16]);
      const local = kept ? null : (localImagePath(m[16]) ?? relativeImagePath(m[16]));
      out.push(
        kept ? (
          <KeptImage key={n++} name={kept} alt={m[15]} />
        ) : local ? (
          <LocalImage key={n++} path={local} alt={m[15]} />
        ) : (
          <span key={n++} className="ca-md-imglink">
            <Icon name="photo" size={12} />
            {inline(`[${m[15] || 'image'}](${m[16]})`, links)}
          </span>
        ),
      );
    }
    last = m.index + m[0].length;
  }
  if (last < text.length) out.push(...(links ? bare(text.slice(last), n++, false, before + text.slice(0, last)) : [text.slice(last)]));
  return out;
}

/** An image, and a follow-up Codex offers, as `inline` reads them: each stands for its words in a
 *  line (`MarkdownLine`). */
const LINE_IMAGE = /!\[([^\]\n]*)\]\([^)\n]+\)/g;
const LINE_FOLLOW_UP = new RegExp(String.raw`(?<![\w:]):codex-followup\[([^\]]*)\]${ATTRS}`, 'g');

/** Markdown cut to one line of a label (a question in the row that opens it, a folded box): its
 *  marks drawn, its links, images and follow-ups only their words, since the line is a button or
 *  reads as one, and its lines run together without their heading and quote marks. A tooltip for
 *  it is `plainOf` (threadFind.ts). */
export function MarkdownLine({ text }: { text: string }) {
  const line = withBreaks(text)
    .replace(/^ {0,3}(?:#{1,6}|>+)\s+/gm, '')
    .replace(LINE_IMAGE, '$1')
    .replace(LINE_FOLLOW_UP, '$1')
    .replace(/\s*[\n\u{2028}]\s*/gu, ' ');
  return <>{inline(line, false)}</>;
}

/** Where a follow-up Codex offers goes when it's clicked: into the box of the session whose
 *  conversation shows it (SessionThread.tsx). Elsewhere a follow-up is its words. */
export const FollowUpContext = createContext<((prompt: string) => void) | null>(null);

/** A follow-up Codex offers, as its app offers it to click: the prompt goes in the session's box,
 *  after what's there, to send or change. */
function FollowUp({ label, prompt }: { label: string; prompt: string }) {
  const put = useContext(FollowUpContext);
  if (!put || !prompt.trim()) {
    return (
      <span className="ca-md-followup" title={prompt || undefined}>
        {label}
      </span>
    );
  }
  return (
    <button
      type="button"
      className="ca-md-followup is-live"
      title={`Put in the box: ${prompt}`}
      onClick={(e) => {
        e.stopPropagation();
        put(prompt);
      }}
    >
      <Icon name="message" size={12} />
      <span>{label}</span>
    </button>
  );
}

/** Whether `el` holds some of what's selected: a drag across a path to select it ends in a click
 *  on it, which shouldn't open it. */
function selectedIn(el: Element): boolean {
  const s = window.getSelection();
  return !!s && !s.isCollapsed && s.containsNode(el, true);
}

/** What a click on a file's name does, in its tooltip. */
const opensIt = (path: string, line: number | null) => `Open ${path}${line != null ? ` at line ${line}` : ''}`;

/** A Markdown link to a file (`[label](file:///…)`, `[label](/abs/path)`, `[label](docs/plan.md)`):
 *  underlined, and opening in the file preview, once its machine has said it's there
 *  (`useNamedFile`); its words alone until then (`words`, which can hold links of their own). */
function FileHref({ at, words, children }: { at: PathAt; words: ReactNode; children: ReactNode }) {
  const file = useNamedFile(at.path);
  const f = useNamedFileActions(file, at.line);
  if (!file) return <>{words}</>;
  return (
    <>
      <a
        className="ca-md-a"
        href={`file://${encodeURI(file.path)}`}
        title={opensIt(file.path, at.line)}
        onClick={(e) => {
          e.preventDefault();
          e.stopPropagation();
          if (!selectedIn(e.currentTarget)) f.open();
        }}
        onContextMenu={f.menu}
      >
        {children}
      </a>
      <FileWhy why={f.why} />
      {f.dialog}
    </>
  );
}

/** A path written as code (`/…`, `~/…` or one from the folder its session works in, filePaths.ts
 *  `pathIn`, `relativeIn`), as it's written, which opens in the file preview once its machine has
 *  said something is there (`useNamedFile`); until then it's plain code. */
function PathCode({ code, at }: { code: ReactNode; at: PathAt }) {
  const file = useNamedFile(at.path);
  const f = useNamedFileActions(file, at.line);
  if (!file) return <code className="ca-ic">{code}</code>;
  return (
    <>
      <code
        className="ca-ic ca-ic-path"
        role="link"
        tabIndex={0}
        title={opensIt(file.path, at.line)}
        onClick={(e) => {
          if (selectedIn(e.currentTarget)) return;
          e.stopPropagation();
          f.open();
        }}
        onKeyDown={(e) => {
          if (e.key !== 'Enter') return;
          e.preventDefault();
          e.stopPropagation();
          f.open();
        }}
        onContextMenu={f.menu}
      >
        {code}
      </code>
      <FileWhy why={f.why} />
      {f.dialog}
    </>
  );
}

/** A file on the session's Mac, as Codex's app shows one it cites: the file's name, then its
 *  folder, which opens and offers its menu as a path written as code does. Named by a full path,
 *  it's a file here without asking; one on another machine only once that has said so. Inside a
 *  link's text (`opens` false) it's only the name. */
export function FileLink({ path, opens = true }: { path: string; opens?: boolean }) {
  const away = useContext(ImagesFrom);
  const there = useNamedFile(opens && away ? path : null);
  const file = useMemo(() => (away ? there : opens && path.startsWith('/') ? { at: { cursor: 0, n: 0, path }, kind: 'file' as const, path, away: false } : null), [away, there, opens, path]);
  const f = useNamedFileActions(file, null);
  const cut = path.lastIndexOf('/');
  const name = path.slice(cut + 1) || path;
  const folder = cut > 0 ? tildePath(path.slice(0, cut)) : '';
  const shown = (
    <>
      <Icon name="file" size={12} />
      <span className="ca-md-file-name">{name}</span>
      {folder && <span className="ca-md-file-dir">{folder}</span>}
    </>
  );
  if (!file) {
    return (
      <span className="ca-md-file" title={away ? `${path}, on the session’s machine` : path}>
        {shown}
      </span>
    );
  }
  return (
    <>
      <button
        type="button"
        className="ca-md-file is-open"
        title={opensIt(path, null)}
        onClick={(e) => {
          e.stopPropagation();
          f.open();
        }}
        onContextMenu={f.menu}
      >
        {shown}
      </button>
      <FileWhy why={f.why} />
      {f.dialog}
    </>
  );
}

/** A block a directive wraps, as a card: what it is along the top with Copy, which copies the
 *  writing alone, without its fences; a writing block's versions to pick between, and an email's
 *  recipients and subject over its body. */
function DirectiveCard({ card }: { card: Card }) {
  const tones = tonesOf(card.text);
  const [tone, setTone] = useState(0);
  const shown = tones[Math.min(tone, tones.length - 1)];
  const kind = cardKind(card);
  const fields = cardFields(card);
  return (
    <div className="ca-md-card">
      <div className="ca-md-card-head">
        <Icon name={kind.icon} size={13} />
        <span className="ca-md-card-title">{kind.label}</span>
        {tones.length > 1 && <Seg className="ca-md-card-tones" label="Versions" options={tones.map((t, j) => ({ id: j, label: toneLabel(t, j) }))} value={tone} onPick={setTone} />}
        {shown.text && <CopyButton text={shown.text} />}
      </div>
      {fields.length > 0 && (
        <dl className="ca-md-card-fields">
          {fields.map(([k, v]) => (
            <Fragment key={k}>
              <dt>{k}</dt>
              <dd>{v}</dd>
            </Fragment>
          ))}
        </dl>
      )}
      {shown.text && <div className="ca-md-card-body">{blocks(shown.text).map(drawBlock)}</div>}
    </div>
  );
}

/** A comment Codex attached to lines of a file, as a card: its title, where, and what it says. */
function CodeComment({ attrs }: { attrs: Record<string, string> }) {
  const { title, body, file, start, end } = attrs;
  const lines = start ? `:${start}${end && end !== start ? `–${end}` : ''}` : '';
  return (
    <div className="ca-md-card is-comment">
      <div className="ca-md-card-head">
        <Icon name="message" size={13} />
        <span className="ca-md-card-title">{inline(title || 'Comment')}</span>
      </div>
      {file && (
        <p className="ca-md-card-where" title={file}>
          {tildePath(file)}
          {lines}
        </p>
      )}
      {body && (
        <div className="ca-md-card-body">
          <p>{inline(body)}</p>
        </div>
      )}
    </div>
  );
}

/** The words of a paragraph that's only a few in bold, and not a sentence: `**What changed**`,
 *  `**Still to do:**`. 393 of them headed what came after in 160 of one Mac's 882 longer replies,
 *  which have few headings written as one (2026-12-23). */
function boldHeading(text: string): string | null {
  const m = /^\*\*([^*\n]{1,80})\*\*(:?)$/.exec(text.trim());
  return m && !/[.!?]$/.test(m[1]) ? m[1] + m[2] : null;
}

/** A fenced block of a review an agent wrote for Codealong (reviewReply.ts): its comments on lines,
 *  or what the PR asks you. Null for any other, and for one that doesn't read, which shows as written. */
function reviewBlock(lang: string, text: string): Block | null {
  const comments = lang === REVIEW_FENCE ? commentsIn(text) : null;
  if (comments) return { kind: 'review', comments, verdict: null };
  const questions = lang === QUESTIONS_FENCE ? questionsIn(text) : null;
  return questions && { kind: 'asked', questions };
}

/** A reply's blocks, the verdict it ends on (reviewReply.ts) drawn on its review's card, or on one of
 *  its own when it has no comments on lines. */
function replyBlocks(text: string): Block[] {
  const { words, verdict } = verdictOf(text);
  const out = blocks(words);
  // A line all in bold over what it's about is a heading, which agents write that way as often.
  out.forEach((b, i) => {
    const said = b.kind === 'para' && i < out.length - 1 ? boldHeading(b.text) : null;
    if (said) out[i] = { kind: 'heading', level: 3, text: said };
  });
  if (!verdict) return out;
  const review = out.find((b) => b.kind === 'review');
  if (review?.kind === 'review') review.verdict = verdict;
  else out.push({ kind: 'review', comments: [], verdict });
  return out;
}

/** A review an agent wrote (reviewReply.ts) as a card: its verdict and how many comments it has,
 *  then each comment under the line it's about, which opens there as a path in a reply does. */
function Review({ comments, verdict }: { comments: LineComment[]; verdict: Verdict | null }) {
  const says = verdict && VERDICTS[verdict];
  return (
    <div className="ca-md-card is-review">
      <div className="ca-md-review-head">
        {says && (
          <span className={cx('ca-tag', 'ca-md-verdict', says.tone)}>
            <Icon name={says.icon} size={12} stroke={2.25} />
            {says.says}
          </span>
        )}
        <span>{commentsSaid(comments.length)}</span>
      </div>
      {comments.map((c, i) => (
        <ReviewComment key={i} comment={c} />
      ))}
    </div>
  );
}

/** What a PR asks you, as its reviewer passes it on (reviewReply.ts), each with the answer it would
 *  pick: you answer over the PR's box (PrAsked.tsx), and none of it is posted. */
function SuggestedAnswers({ questions }: { questions: SuggestedAnswer[] }) {
  return (
    <div className="ca-md-card is-review">
      <div className="ca-md-review-head">
        <Icon name="help" size={12} />
        <span>{questions.length === 1 ? '1 question for you, shown over the PR’s box' : `${questions.length} questions for you, shown over the PR’s box`}</span>
      </div>
      {questions.map((q, i) => (
        <div key={i} className="ca-md-review-comment">
          <div className="ca-md-review-body">{blocks(q.question).map(drawBlock)}</div>
          {q.answer && <div className="ca-md-review-where">Suggests: {q.answer}</div>}
        </div>
      ))}
    </div>
  );
}

function ReviewComment({ comment: c }: { comment: LineComment }) {
  const { dir, name } = splitPath(c.path);
  const at = useMemo(() => ({ path: c.path, line: c.line }), [c.path, c.line]);
  return (
    <div className="ca-md-review-comment">
      <div className="ca-md-review-where">
        <PathCode
          code={
            <>
              {dir && <span className="ca-md-review-dir">{dir}/</span>}
              {`${name}:${c.line}`}
            </>
          }
          at={at}
        />
      </div>
      <div className="ca-md-review-body">{blocks(withLead(c.body)).map(drawBlock)}</div>
    </div>
  );
}

/** Directives alone on their lines that show as one (directives.ts `leavesAt`): a code comment as a
 *  card, steps in git as one row, any other as a line of its own. */
function Leaves({ leaves }: { leaves: Leaf[] }) {
  const [first] = leaves;
  if (first.name === 'code-comment') return <CodeComment attrs={first.attrs} />;
  if (leaves.length > 1 || first.name.startsWith('git-')) return <GitSteps steps={leaves} />;
  const shown = leafShown(first);
  return (
    <div className="ca-md-leaf">
      <Icon name={shown.icon} size={13} />
      <div className="ca-md-leaf-text">
        <span className="ca-md-leaf-words">
          {shown.words}
          {shown.thread && (
            <>
              {' '}
              <SessionLink name={shown.thread} unknown={null} />
            </>
          )}
        </span>
        {shown.detail && <span className="ca-md-leaf-detail">{shown.detail}</span>}
      </div>
    </div>
  );
}

/** Codex's steps in git in one folder, as it writes them at the end of a reply, in one row: what
 *  each did, the branch it named and the PR it opened, which shows in Codealong as any PR's link
 *  does. The folder is the row's tooltip, as the session's header names its own; the row's icon is
 *  the last step's. */
function GitSteps({ steps }: { steps: Leaf[] }) {
  const shown = steps.map(leafShown);
  const cwd = steps[0].attrs.cwd;
  return (
    <div className="ca-md-leaf" title={cwd ? tildePath(cwd) : undefined}>
      <Icon name={shown[shown.length - 1].icon} size={13} />
      <span className="ca-md-leaf-text is-row">
        {shown.map((s, j) => (
          <span key={j} className="ca-md-leaf-step">
            {s.words}
            {s.branch && (
              <>
                {' '}
                <code className="ca-ic">{s.branch}</code>
              </>
            )}
            {s.url && (
              <>
                {' '}
                <Link url={s.url} />
              </>
            )}
          </span>
        ))}
      </span>
    </div>
  );
}

/** A slide carousel (`carousel` fence with `<!-- slide -->` dividers), as Antigravity artifacts
 *  embed light/dark pairs or walkthrough steps. */
function Carousel({ slides }: { slides: string[] }) {
  const [at, setAt] = useState(0);
  const index = Math.min(at, slides.length - 1);
  return (
    <div className="ca-md-carousel">
      {slides.length > 1 && (
        <div className="ca-md-carousel-head">
          <span>
            Slide {index + 1} of {slides.length}
          </span>
          <span className="ca-md-carousel-nav">
            <Button variant="ghost" size="sm" icon="chevron-left" aria-label="Previous slide" disabled={index === 0} onClick={() => setAt((n) => Math.max(0, n - 1))} />
            <Button variant="ghost" size="sm" icon="chevron-right" aria-label="Next slide" disabled={index >= slides.length - 1} onClick={() => setAt((n) => Math.min(slides.length - 1, n + 1))} />
          </span>
        </div>
      )}
      <div className="ca-md-carousel-body">{blocks(slides[index]).map(drawBlock)}</div>
    </div>
  );
}

/** What a list item or a table's cell holds: its first line's paragraph as a line of its own, then
 *  what's under it (a nested list, a paragraph, a code block) as blocks. */
function drawHeld([first, ...rest]: Block[]): ReactNode {
  return (
    <>
      {first?.kind === 'para' ? inline(first.text) : first ? drawBlock(first, 0) : null}
      {rest.map((b, k) => drawBlock(b, k + 1))}
    </>
  );
}

const drawCell = (cell: Cell): ReactNode => (typeof cell === 'string' ? inline(cell) : drawHeld(cell));

/** A paragraph. One with images in it (kept or local) shows its words and images one under
 *  another, as Codealong's own messages do (DescriptionEditor.tsx `DescriptionView`), rather than an image
 *  pressed against the line above it. */
function paragraph(text: string, key: number): ReactNode {
  const nodes = inline(text);
  const image = (n: ReactNode) => isValidElement(n) && (n.type === KeptImage || n.type === LocalImage);
  if (!nodes.some(image)) return <p key={key}>{nodes}</p>;
  const out: ReactNode[] = [];
  let words: ReactNode[] = [];
  const said = () => {
    // The line breaks around an image are what put it on a line of its own; the words keep their
    // indentation, as a prompt's do.
    const edged = words.map((n, j) => {
      if (typeof n !== 'string') return n;
      const s = j === 0 ? n.replace(/^\n+/, '') : n;
      return j === words.length - 1 ? s.replace(/\n+$/, '') : s;
    });
    if (edged.some((n) => typeof n !== 'string' || n.trim() !== '')) out.push(<p key={`w${out.length}`}>{edged}</p>);
    words = [];
  };
  for (const n of nodes) {
    if (image(n)) {
      said();
      out.push(n);
    } else words.push(n);
  }
  said();
  return (
    <div key={key} className="ca-md-para">
      {out}
    </div>
  );
}

/** Past this many characters a fenced block shows plain: highlight.js colors it as the
 *  conversation draws, and a long one would hold that up. */
const COLORS_UP_TO = 10_000;

/** Blocks colored already, by language and code, so a conversation drawn again (another session
 *  and back, the peek opened again) doesn't color them again; the least recently drawn go first. */
const colored = new Map<string, Run[][] | null>();
const KEEP_COLORED = 200;

function coloredLines(syntax: Syntax, code: string, language: string): Run[][] | null {
  const key = `${language}\n${code}`;
  let lines = colored.get(key);
  if (lines === undefined) lines = syntax.lines(code, language);
  colored.delete(key);
  colored.set(key, lines);
  if (colored.size > KEEP_COLORED) colored.delete(colored.keys().next().value as string);
  return lines;
}

/** A fenced block, with Copy, and Run where it's shell commands: in its language's colors once
 *  highlight.js is in (syntax.ts), which only a block whose fence names a language loads, and
 *  plain till then. One still being written stays plain until its fence closes, rather than being
 *  colored again with each frame of its reply; so does one past `COLORS_UP_TO`, and one in a
 *  language highlight.js doesn't know. */
function Fenced({ block: b }: { block: Extract<Block, { kind: 'code' }> }) {
  const colors = b.closed && b.text.length <= COLORS_UP_TO && fenceNamesLanguage(b.lang);
  const syntax = useSyntax(colors);
  // Its elements too, kept while its lines are: a reply streaming in draws this block again with
  // every frame once it's closed, and React passes over elements it was given before.
  const code = useMemo(() => {
    const language = colors && syntax ? syntax.fence(b.lang) : null;
    const lines = syntax && language ? coloredLines(syntax, b.text, language) : null;
    return lines && toned(lines);
  }, [colors, syntax, b.lang, b.text]);
  return (
    <CodeBlock text={b.text} run={b.shell ? { session: b.session } : b.bare ? { ifCommands: true } : undefined}>
      {code}
    </CodeBlock>
  );
}

/** Code's lines as runs of its tones (syntax.ts `runsOf`), for a `pre`. */
function toned(lines: Run[][]): ReactNode {
  return lines.map((line, i) => (
    <Fragment key={i}>
      {i > 0 && '\n'}
      {line.map((r, j) =>
        r.tone ? (
          <span key={j} className={`ca-syn-${r.tone}`}>
            {r.text}
          </span>
        ) : (
          r.text
        ),
      )}
    </Fragment>
  ));
}

/** Inline LaTeX rendered as native MathML once Temml loads (`useMath`); shows its raw source
 *  until then, or when the expression doesn't parse as LaTeX. */
function MathInline({ expr, raw, display = false }: { expr: string; raw: string; display?: boolean }) {
  const engine = useMath(true);
  const rendered = useMemo(() => (engine ? engine.render(expr, display) : null), [engine, expr, display]);
  if (!rendered) return <span className="ca-md-math-raw">{raw}</span>;
  return <span className="ca-md-math">{rendered}</span>;
}

/** A standalone display equation (`$$ … $$` or `\[ … \]`). Stays plain while still streaming in
 *  (`closed` false) and falls back to its raw source if Temml can't parse it. */
function MathDisplay({ block }: { block: Extract<Block, { kind: 'math' }> }) {
  const engine = useMath(block.closed);
  const rendered = useMemo(() => (block.closed && engine ? engine.render(block.text, true) : null), [block.closed, block.text, engine]);
  if (!rendered) return <p className="ca-md-math-raw">{block.raw}</p>;
  return <div className="ca-md-math-block">{rendered}</div>;
}

function drawBlock(b: Block, i: number): ReactNode {
  switch (b.kind) {
    case 'heading':
      return (
        <p key={i} className={`ca-md-h ca-md-h${Math.min(b.level, 3)}`}>
          {inline(b.text)}
        </p>
      );
    case 'para':
      return paragraph(b.text, i);
    case 'list': {
      const Tag = b.ordered ? 'ol' : 'ul';
      return (
        <Tag key={i} start={b.start}>
          {b.items.map((item, j) => (
            <li key={j}>{drawHeld(item)}</li>
          ))}
        </Tag>
      );
    }
    case 'quote':
      return <blockquote key={i}>{inline(b.text)}</blockquote>;
    case 'code':
      return <Fenced key={i} block={b} />;
    case 'table':
      return (
        <div key={i} className="ca-md-table">
          <table>
            <thead>
              <tr>
                {b.head.map((c, j) => (
                  <th key={j} style={b.align[j] ? { textAlign: b.align[j] } : undefined}>
                    {drawCell(c)}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {b.rows.map((r, k) => (
                <tr key={k}>
                  {r.map((c, j) => (
                    <td key={j} style={b.align[j] ? { textAlign: b.align[j] } : undefined}>
                      {drawCell(c)}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      );
    case 'rule':
      return <hr key={i} />;
    case 'card':
      return <DirectiveCard key={i} card={b} />;
    case 'leaves':
      return <Leaves key={i} leaves={b.leaves} />;
    case 'carousel':
      return <Carousel key={i} slides={b.slides} />;
    case 'review':
      return <Review key={i} comments={b.comments} verdict={b.verdict} />;
    case 'asked':
      return <SuggestedAnswers key={i} questions={b.questions} />;
    case 'math':
      return <MathDisplay key={i} block={b} />;
  }
}

/** Memoized: a thread re-renders every clock tick, and its messages' text doesn't change.
 *  `written`: a prompt of yours, which shows as you typed it but for its marks: its line breaks
 *  and indentation stay, and a blank line between paragraphs is a line's height, as it was before
 *  prompts were drawn as Markdown, rather than a reply's narrower gap. */
export const Markdown = memo(function Markdown({ text, className, written = false }: { text: string; className?: string; written?: boolean }) {
  return <div className={cx('ca-md', written && 'is-written', className)}>{(written ? blocks(text, true) : replyBlocks(text)).map(drawBlock)}</div>;
});
