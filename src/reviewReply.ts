// A review as an agent writes one for Codealong (autoreview/format.rs `LAYOUT`): what it makes of
// the PR, its comments on lines in a `review-comments` block of JSON, what the PR asks you with
// the answers it suggests in a `questions-for-you` one, and its verdict on the last line. The
// engine reads it to post the review or hand it back, and takes the questions out for you alone; in
// the reviewer's own conversation it's drawn as the review it is (ui/Markdown.tsx `Review`), not as
// the JSON it was asked for.

import type { LineComment } from './types';

/** The language its block of comments names on its fence. */
export const REVIEW_FENCE = 'review-comments';

/** The language its block of questions for you names on its fence (autoreview/questions.rs). */
export const QUESTIONS_FENCE = 'questions-for-you';

/** A question of such a block, and the answer it would pick. */
export interface SuggestedAnswer {
  question: string;
  answer: string | null;
}

/** The questions in a `questions-for-you` block; null when it doesn't read, so it shows as written. */
export function questionsIn(json: string): SuggestedAnswer[] | null {
  let items: unknown;
  try {
    items = JSON.parse(json);
  } catch {
    return null;
  }
  if (!Array.isArray(items)) return null;
  const said = (v: unknown) => (typeof v === 'string' ? v.trim() : '');
  const out = (items as (Record<string, unknown> | null)[]).map((it) => {
    const options = Array.isArray(it?.options) ? (it.options as (Record<string, unknown> | null)[]) : [];
    return { question: said(it?.question), answer: said(options.find((o) => o?.recommended === true)?.label) || null };
  });
  return out.every((q) => q.question) ? out : null;
}

export type Verdict = 'approve' | 'comment' | 'request changes';

/** The comments in a `review-comments` block; null when it doesn't read as the engine reads it
 *  (format.rs `parse_reply`), so the block shows as written and nothing in it is lost. */
export function commentsIn(json: string): LineComment[] | null {
  let items: unknown;
  try {
    items = JSON.parse(json);
  } catch {
    return null;
  }
  if (!Array.isArray(items)) return null;
  const comments: LineComment[] = [];
  for (const it of items as Record<string, unknown>[]) {
    const text = (k: string) => (typeof it?.[k] === 'string' ? (it[k] as string).trim() : '');
    const line = typeof it?.line === 'number' ? it.line : /^\d+$/.test(text('line')) ? Number(text('line')) : NaN;
    if (!text('path') || !text('body') || !Number.isInteger(line) || line < 0) return null;
    comments.push({ path: text('path').replace(/^(?:b\/)+/, ''), line, body: text('body') });
  }
  return comments;
}

/** A line that says a verdict, Markdown's emphasis and all, as the engine reads one (autoreview.rs
 *  `verdict_line`); null for any other. */
function verdictLine(line: string): Verdict | null {
  const says = /^verdict:(.*)$/i.exec(line.trim().replace(/^[*_`]+|[*_`]+$/g, '').trim())?.[1];
  const verdict = says
    ?.trim()
    .replace(/^[*_`.]+|[*_`.]+$/g, '')
    .trim()
    .toLowerCase()
    .replace(/-/g, ' ');
  return verdict === 'approve' || verdict === 'comment' || verdict === 'request changes' ? verdict : null;
}

/** A reply's words and the verdict it ends on. The engine takes the last such line wherever it is;
 *  here only a reply's last line is one, since any agent's reply is drawn this way: a line in the
 *  middle of one stays where it was written, and reads as it did. */
export function verdictOf(reply: string): { words: string; verdict: Verdict | null } {
  const said = reply.trimEnd();
  const at = said.lastIndexOf('\n') + 1;
  const verdict = verdictLine(said.slice(at));
  return verdict ? { words: said.slice(0, at), verdict } : { words: reply, verdict: null };
}

/** What a verdict says of the PR, and how many comments it came with. */
export const VERDICTS: Record<Verdict, { says: string; icon: string; tone: string }> = {
  approve: { says: 'Approve', icon: 'check', tone: 'is-approve' },
  comment: { says: 'Comment', icon: 'message', tone: 'is-comment' },
  'request changes': { says: 'Request changes', icon: 'file-diff', tone: 'is-changes' },
};
export const commentsSaid = (n: number) => (n === 0 ? 'No comments' : n === 1 ? '1 comment' : `${n} comments`);

/** A comment with its first sentence, which says what's wrong, in bold, so a review can be read
 *  down its findings. As it's written where its first line isn't words, has marks of its own, or
 *  is one long sentence. */
export function withLead(body: string): string {
  const [first] = body.split('\n', 1);
  if (/^\s*(?:[-*+>#|]|\d+[.)]\s|`{3})/.test(first) || /[*_]{2}|\]\(/.test(first)) return body;
  // To the first full stop that ends a sentence, passing over code, whose dots don't.
  const lead = /^(?:`[^`]*`|[^`.]|\.(?!\s))+\.(?=\s|$)/.exec(first)?.[0];
  return lead && lead.length <= 220 ? `**${lead}**${body.slice(lead.length)}` : body;
}

/** A reply as its review reads, for ⌘F (threadFind.ts): each comment by where it is and what it
 *  says, and the verdict as its chip has it. A reply with neither is as it was. */
export function plainReview(reply: string): string {
  const { words, verdict } = verdictOf(reply);
  let review = false;
  const read = words.replace(/^```review-comments[ \t]*\n([\s\S]*?)\n```[ \t]*$/gm, (block, json: string) => {
    const comments = commentsIn(json);
    if (!comments) return block;
    review = true;
    return comments.map((c) => `${c.path}:${c.line}\n${c.body}`).join('\n\n');
  }).replace(/^```questions-for-you[ \t]*\n([\s\S]*?)\n```[ \t]*$/gm, (block, json: string) => {
    const questions = questionsIn(json);
    if (!questions) return block;
    review = true;
    return questions.map((q) => [q.question, q.answer].filter(Boolean).join('\n')).join('\n\n');
  });
  if (!review && !verdict) return reply;
  return verdict ? `${read.trimEnd()}\n\n${VERDICTS[verdict].says}` : read;
}
