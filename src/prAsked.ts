// What a PR asks you (`PrItem.asked`, the engine's board/asked.rs): the questions its description or
// its discussion has for you, with answers suggested, by a bot of yours in its own card or by the
// agent that reviewed it. What its rows say of it, and the reply your picks make.

import { prRefOf } from './prLinks';
import type { Answers, BotAsk, BotItem, PrItem, PrQuestion } from './types';

/** Where your picks for a PR's questions are kept as you go from it and back (drafts.ts): by the
 *  PR, and each by its question's words, so a later review that asks the same again finds them. */
export const askedDraftKey = (pr: string) => `prasked:${pr.toLowerCase()}`;
/** What the picks kept there are of. */
export const ASKED = 'asked';

/** Whether something an ask is about (`BotAsk.about`) is the PR: by its link, or as `owner/name#12`. */
const names = (about: string, key: string): boolean => (prRefOf(about.trim())?.key ?? about.trim().toLowerCase()) === key.toLowerCase();

/** The bot that asks you about a PR, with only its open cards about it, each saying whose it is,
 *  which nothing else does over a PR's box, and not which PR, which is the one shown. Null while
 *  none does. */
export function askingBot(pr: Pick<PrItem, 'key' | 'asked'>, bots: readonly BotItem[] | undefined): BotItem | null {
  const by = pr.asked?.bot;
  if (!by || by.preparing) return null;
  const bot = bots?.find((b) => b.id === by.id);
  const asks = (bot?.asks ?? []).filter((a) => a.about?.some((x) => names(x, pr.key)));
  if (!bot || asks.length === 0) return null;
  const here = (a: BotAsk): BotAsk => ({ ...a, title: a.title?.trim() ? `${bot.name}: ${a.title.trim()}` : a.title, about: a.about?.filter((x) => !names(x, pr.key)) });
  return { ...bot, asks: asks.map(here) };
}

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
