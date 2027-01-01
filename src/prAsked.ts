// What a PR asks you (`PrItem.asked`, the engine's board/asked.rs): the questions its description or
// its discussion has for you (with answers suggested by the agent that reviewed it), or a card from
// a teammate's agent. What its draft key is, and the reply your picks make.

import type { Answers, PrQuestion } from './types';

/** Where your picks for a PR's questions are kept as you go from it and back (drafts.ts): by the
 *  PR, and each by its question's words, so a later review that asks the same again finds them. */
export const askedDraftKey = (pr: string) => `prasked:${pr.toLowerCase()}`;
/** What the picks kept there are of. */
export const ASKED = 'asked';

/** What an answer says on the PR: the reply its reviewer wrote for that choice, or your own words. */
function replyOf(q: PrQuestion, answer: string): string {
  const at = q.question.options.findIndex((o) => o.label === answer);
  return (at < 0 ? answer : (q.replies[at] ?? answer)).trim();
}

/** Your answers as one comment on the PR: the reply alone to one question, else a list, each under
 *  the name of its question. The questions with no answer yet are left out. */
export function askedReply(questions: readonly PrQuestion[], answers: Answers): string {
  const said = questions.flatMap((q) => {
    const given = answers[q.question.question];
    const reply = given === undefined ? '' : replyOf(q, Array.isArray(given) ? given.join(', ') : given);
    return reply ? [{ header: q.question.header?.trim(), reply }] : [];
  });
  if (questions.length === 1) return said[0]?.reply ?? '';
  return said.map(({ header, reply }) => `- ${header ? `**${header}:** ` : ''}${reply.replace(/\n(?=.)/g, '\n  ')}`).join('\n');
}
