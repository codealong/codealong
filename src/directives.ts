// The directives Codex's app draws in a reply (codex.md has what its instructions to the model
// say, and what its app makes of each): a writing block, a finished piece of writing to use
// elsewhere, wrapped as `:::writing{variant="email" id="83147" subject="…"}` … `:::`, with
// `---tone <label>` before each of two or three versions; a follow-up to click
// (`:codex-followup[label]{prompt="…"}`); a file it cites (`:codex-file-citation{path="…"
// purpose="output"}`); a mark where it answers a passage you annotated
// (`:codex-annotation{index="2"}`); and, alone on a line (`leavesAt`), a comment on lines of a file
// (`::code-comment{…}`), a step it took in git (`::git-push{cwd="…" branch="…"}`), an automation
// run's inbox item, a chat it started, what it did in the browser, its run archived. Markdown.tsx
// draws them, and the thread's find (threadFind.ts) reads them as they're drawn. Inside code
// they're code.

import { prLabel, prRefOf } from './prLinks';

/** A directive's attributes, as `{variant="email" id="83147" start=10}` writes them. Codex escapes
 *  a quote in a quoted value (`\"`), and a backslash before one, and nothing else: `\d` in a
 *  prompt stays `\d`. */
export function attrsOf(src: string): Record<string, string> {
  const out: Record<string, string> = {};
  for (const m of src.matchAll(/([A-Za-z][\w-]*)=(?:"((?:[^"\\]|\\.)*)"|([^\s"}]+))/g)) out[m[1]] = m[2] != null ? m[2].replace(/\\(["\\])/g, '$1') : m[3];
  return out;
}

/** A block a directive wraps opens with `:::name{attributes}` alone on its line and closes with
 *  `:::` alone on one, as Codex's writing blocks do. */
const CARD_OPEN = /^\s*:::([A-Za-z][\w-]*)\s*(\{.*\})?\s*$/;
const CARD_CLOSE = /^\s*:::\s*$/;
/** A directive's attributes in a line, quoted values holding `}` and escaped quotes. */
export const ATTRS = String.raw`\{((?:[^}"]|"(?:[^"\\]|\\.)*")*)\}`;
/** A directive alone on its line, `::name{attributes}` (remark-directive's leaf), as Codex
 *  writes a comment on lines of a file:
 *  `::code-comment{title="[P2] Off-by-one" body="…" file="/path/foo.ts" start=10 end=11}`. Its
 *  braces end at the first `}` outside quotes, so two on one line, or words after one, stay text
 *  rather than the rest going unseen. */
const LEAF = new RegExp(String.raw`^\s*::([A-Za-z][\w-]*)(${ATTRS})\s*$`);
/** One attribute: a name, then a quoted value or a bare one, which holds no `=`. */
const ATTR = String.raw`[A-Za-z][\w-]*=(?:"(?:[^"\\]|\\.)*"|[^\s"}=]+)`;
/** Braces holding attributes as a directive writes them and nothing else: a name Codex isn't known
 *  to use is a directive only with these, so CSS's `::selection{color:red}` on a line stays text.
 *  Space between attributes is required and a bare value holds no `=`, so a run of them splits one
 *  way only: otherwise `{ab=ab=ab=…"}` could be split exponentially many ways before failing, with
 *  the window drawing it. */
const ONLY_ATTRS = new RegExp(String.raw`^\{\s*(?:${ATTR}(?:\s+${ATTR})*)?\s*\}$`);
/** The leaves Codex's app knows (its renderer's list, 26.1120), read however their attributes
 *  are written. */
const KNOWN_LEAVES = new Set(['code-comment', 'git-stage', 'git-commit', 'git-create-branch', 'git-push', 'git-create-pr', 'inbox-item', 'created-thread', 'browser-complete', 'archive-thread', 'thread-purpose-changed', 'pr-auto-fix-progress']);
const TONE = /^\s*---tone\s+(.+?)\s*$/;
const FENCE = /^\s*```/;

/** Whether a line opens a block a directive wraps. */
export const opensCard = (line: string) => CARD_OPEN.test(line);

/** A directive alone on its line. */
export interface Leaf {
  name: string;
  attrs: Record<string, string>;
}

/** The directive a line is, alone on it, or null. */
function leafOf(line: string): Leaf | null {
  const m = LEAF.exec(line);
  return m && (KNOWN_LEAVES.has(m[1]) || ONLY_ATTRS.test(m[2])) ? { name: m[1], attrs: attrsOf(m[2]) } : null;
}

/** Whether a line is a directive alone on it, which ends a paragraph. */
export const opensLeaf = (line: string) => line.trimStart().startsWith('::') && leafOf(line) != null;

const isGitStep = (leaf: Leaf) => leaf.name.startsWith('git-');

/** The directives alone on their lines from line i on that show as one, and the line after them:
 *  Codex's steps in git one after another in one folder (blank lines between them too) as one
 *  row, as it writes them at the end of a reply (stage, commit, push, open a PR), any other alone. */
export function leavesAt(lines: string[], i: number): { leaves: Leaf[]; next: number } | null {
  const first = opensLeaf(lines[i]) ? leafOf(lines[i]) : null;
  if (!first) return null;
  const leaves = [first];
  let next = i + 1;
  for (let j = next; isGitStep(first) && j < lines.length; j++) {
    if (!lines[j].trim()) continue;
    const step = leafOf(lines[j]);
    if (!step || !isGitStep(step) || step.attrs.cwd !== first.attrs.cwd) break;
    leaves.push(step);
    next = j + 1;
  }
  return { leaves, next };
}

/** What a directive alone on its line shows: its icon and words, and what it names: a branch, a
 *  link (a PR's, which reads as GitHub shortens it), a chat it started, a line under it. */
export interface LeafShown {
  icon: string;
  words: string;
  branch?: string;
  url?: string;
  thread?: string;
  detail?: string;
}

/** A directive's name as words: `thread-purpose-changed` is "Thread purpose changed". */
const named = (name: string) => name.replace(/[-_]+/g, ' ').replace(/^./, (c) => c.toUpperCase());

/** What a directive alone on its line shows, as Codex's app shows it near enough: a step in git
 *  by what it did, an automation run's inbox item by its title over its summary, a chat it
 *  started as a link to it, what it did in the browser by its title. One it isn't known to write
 *  is its name, with its title or summary under it. */
export function leafShown({ name, attrs }: Leaf): LeafShown {
  const draft = attrs.isDraft === 'true';
  switch (name) {
    case 'git-stage':
      return { icon: 'check', words: 'Staged' };
    case 'git-commit':
      return { icon: 'commit', words: 'Committed' };
    case 'git-create-branch':
      return { icon: 'branch', words: 'Created branch', branch: attrs.branch };
    case 'git-push':
      return { icon: 'arrow-up', words: 'Pushed', branch: attrs.branch };
    case 'git-create-pr':
      return { icon: draft ? 'pr-draft' : 'pr', words: draft ? 'Opened draft' : 'Opened', url: attrs.url };
    case 'inbox-item':
      return { icon: 'inbox', words: attrs.title || 'Inbox item', detail: attrs.summary };
    case 'created-thread':
      return { icon: 'message-circle', words: attrs.kind === 'chatgpt' ? 'Started a ChatGPT chat' : 'Started a chat', thread: attrs.threadId };
    case 'browser-complete':
      return { icon: 'world', words: attrs.title || 'Done in the browser' };
    case 'archive-thread':
      return { icon: 'archive', words: 'Archived this chat' };
    default:
      return { icon: 'bolt', words: named(name), detail: attrs.title ?? attrs.summary ?? attrs.display_name ?? attrs.description };
  }
}

/** The link a step names as it reads: a PR's as GitHub shortens it. */
const urlWords = (url: string) => {
  const pr = prRefOf(url);
  return pr ? prLabel(pr) : url;
};

/** Directives alone on their lines as plain text, as they're drawn: a code comment as its title,
 *  file and what it says, steps in git as a row of them, any other as its words and what it names. */
export function leavesPlain(leaves: Leaf[]): string {
  const [first] = leaves;
  if (first.name === 'code-comment') return [first.attrs.title || 'Comment', first.attrs.file, first.attrs.body].filter(Boolean).join(' ');
  return leaves
    .map(leafShown)
    .map((s) => [s.words, s.branch, s.url && urlWords(s.url), s.detail].filter(Boolean).join(' '))
    .join(' · ');
}

export interface Card {
  name: string;
  attrs: Record<string, string>;
  /** What's between its fences. One still being written has no `:::` yet and holds the rest. */
  text: string;
}

/** The block a directive wraps that opens at line i, and the line after it, or null. A `:::`
 *  inside a code block in it is the code's, not its end. */
export function cardAt(lines: string[], i: number): { card: Card; next: number } | null {
  const open = CARD_OPEN.exec(lines[i]);
  if (!open) return null;
  const body: string[] = [];
  let fenced = false;
  let j = i + 1;
  while (j < lines.length && (fenced || !CARD_CLOSE.test(lines[j]))) {
    if (FENCE.test(lines[j])) fenced = !fenced;
    body.push(lines[j++]);
  }
  return { card: { name: open[1], attrs: attrsOf(open[2] ?? ''), text: body.join('\n') }, next: j + 1 };
}

/** What a writing block's header calls it, by its variant, when it has no title of its own. */
const WRITING: Record<string, { label: string; icon: string }> = {
  email: { label: 'Email', icon: 'mail' },
  chat_message: { label: 'Message', icon: 'message' },
  social_post: { label: 'Post', icon: 'message-circle' },
  document: { label: 'Document', icon: 'file-text' },
  slides: { label: 'Presentation outline', icon: 'layout' },
};

/** What a card says it is along its top, and its icon: a writing block's title or variant,
 *  another directive's name. */
export function cardKind({ name, attrs }: Card): { label: string; icon: string } {
  const kind = name === 'writing' ? (WRITING[attrs.variant ?? ''] ?? { label: 'Writing', icon: 'pencil' }) : { label: name.replace(/[-_]+/g, ' ').replace(/^./, (c) => c.toUpperCase()), icon: 'note' };
  return attrs.title ? { ...kind, label: attrs.title } : kind;
}

/** An email's recipients and subject, as they show over its body. */
export function cardFields({ name, attrs }: Card): [string, string][] {
  if (name !== 'writing') return [];
  const fields: [string, string | undefined][] = [
    ['To', attrs.recipient],
    ['Cc', attrs.cc],
    ['Bcc', attrs.bcc],
    ['Subject', attrs.subject],
  ];
  return fields.filter((f): f is [string, string] => !!f[1]);
}

/** A writing block's versions, each led by `---tone <label>` alone on its line, as Codex offers two
 *  or three of one piece; a block with none is one version without a label. A line in a code
 *  block is the code's. */
export function tonesOf(text: string): { label: string; text: string }[] {
  const out: { label: string; text: string }[] = [];
  let label = '';
  let lines: string[] = [];
  let fenced = false;
  const end = () => {
    const t = lines.join('\n').trim();
    if (label || t) out.push({ label, text: t });
  };
  for (const line of text.split('\n')) {
    if (FENCE.test(line)) fenced = !fenced;
    const m = fenced ? null : TONE.exec(line);
    if (!m) {
      lines.push(line);
      continue;
    }
    end();
    label = m[1];
    lines = [];
  }
  end();
  return out.length > 0 ? out : [{ label: '', text: '' }];
}

/** What a version's button says. */
export const toneLabel = (t: { label: string }, j: number) => t.label || `Version ${j + 1}`;

/** Inline code, a follow-up (its label, then attributes), a cited file or a mark where Codex
 *  answers an annotation, matched left to right as Markdown.tsx's `inline` matches them: a
 *  directive takes its quoted attributes whole, backticks in a prompt included, and a directive
 *  inside inline code is code. */
const INLINE = new RegExp(String.raw`(\`[^\`]+\`)|(?<![\w:]):codex-followup\[([^\]]*)\]${ATTRS}|(?<![\w:]):codex-file-citation${ATTRS}|(?<![\w:]):codex-annotation${ATTRS}`, 'g');

/** What a mark where Codex answers a passage you annotated says: which one, as it numbers them. */
export const annotationWords = (attrs: Record<string, string>) => `Annotation ${attrs.index ?? ''}`.trim();

/** An inline directive as plain text, as `INLINE` matches it: code as it's written, a follow-up
 *  as its words, a cited file as its path, an annotation's mark as what it says. */
function plainInline(m: string, code?: string, label?: string, _prompt?: string, cited?: string, annotation?: string): string {
  if (code != null) return m;
  if (label != null) return label;
  if (cited != null) return attrsOf(cited).path ?? '';
  return annotationWords(attrsOf(annotation ?? ''));
}

/** A reply with Codex's directives as Markdown.tsx draws them, for reading as plain text: a card
 *  as what its top says (what it is, its versions, an email's fields) and the version it shows
 *  first, a directive alone on its line as `leavesPlain` reads it, a follow-up as its words and a
 *  cited file as its path. Code is left as it's written. */
export function plainDirectives(markdown: string): string {
  const lines = markdown.split('\n');
  const out: string[] = [];
  let fenced = false;
  for (let i = 0; i < lines.length; ) {
    const line = lines[i];
    if (FENCE.test(line)) fenced = !fenced;
    const at = fenced ? null : cardAt(lines, i);
    if (at) {
      const tones = tonesOf(at.card.text);
      const top = [cardKind(at.card).label, ...(tones.length > 1 ? tones.map(toneLabel) : []), ...cardFields(at.card).flat()];
      out.push(top.join(' '), plainDirectives(tones[0].text));
      i = at.next;
      continue;
    }
    const leaves = fenced ? null : leavesAt(lines, i);
    if (leaves) {
      out.push(leavesPlain(leaves.leaves));
      i = leaves.next;
      continue;
    }
    out.push(fenced || FENCE.test(line) ? line : line.replace(INLINE, plainInline));
    i++;
  }
  return out.join('\n');
}
