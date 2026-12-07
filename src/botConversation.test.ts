import { describe, expect, it } from 'vitest';
import { aboutText, botRows, botViewOf, isQuiet, landingWords, showBotConversation, showBotSession, unanswered } from './botConversation';
import type { BotEntry } from './types';

const entry = (kind: BotEntry['kind'], at: number, more: Partial<BotEntry> = {}): BotEntry => ({ kind, at, ...more });

describe('a bot’s conversation', () => {
  it('folds turns in a row that said nothing to you into one row, and shows the rest as they are', () => {
    const rows = botRows([
      entry('took-over', 1, { text: 'Session 2 took over', n: 2 }),
      entry('turn', 2, { cause: 'Weekday sweep', text: 'Nothing new.' }),
      entry('turn', 3, { cause: 'Your helper “Rotate keys”' }),
      entry('you', 4, { text: 'Anything due?' }),
      entry('reply', 5, { text: 'One: the signing key.', heard: 4 }),
      entry('turn', 6, { cause: 'A message from another session' }),
      entry('turn', 7, { cause: 'Weekday sweep', failed: true }),
      entry('post', 8, { text: 'The keys are rotated.' }),
    ]);
    expect(rows.map((r) => (r.kind === 'quiet' ? `quiet×${r.entries.length}` : `${r.kind}@${r.entry.at}`))).toEqual(['took-over@1', 'quiet×2', 'you@4', 'said@5', 'quiet×1', 'said@7', 'said@8']);
  });

  it('says a turn that failed, and a reply with words, aren’t quiet; a turn or a wordless reply is', () => {
    expect(isQuiet(entry('turn', 1))).toBe(true);
    expect(isQuiet(entry('turn', 1, { posts: 2 }))).toBe(true);
    expect(isQuiet(entry('turn', 1, { failed: true }))).toBe(false);
    expect(isQuiet(entry('reply', 1, { text: '  ' }))).toBe(true);
    expect(isQuiet(entry('reply', 1, { text: 'Done.' }))).toBe(false);
    expect(isQuiet(entry('reply', 1, { failed: true }))).toBe(false);
    expect(isQuiet(entry('post', 1, { text: 'Hi' }))).toBe(false);
  });

  it('knows what you wrote that no reply answered yet, as the engine counts it', () => {
    const asked = [entry('you', 1, { text: 'a' }), entry('reply', 5, { text: 'A', heard: 1 }), entry('you', 6, { text: 'b' }), entry('you', 7, { text: 'c' })];
    expect(unanswered(asked).map((e) => e.text)).toEqual(['b', 'c']);
    expect(unanswered([...asked, entry('reply', 9, { text: 'B and C', heard: 7 })])).toEqual([]);
    expect(unanswered([entry('you', 1)]).length).toBe(1);
  });

  it('shows what a post is about as links its Markdown draws as chips, leaving out what names nothing', () => {
    expect(aboutText(['claude:claude:k1', 't-abcdefgh12', 's-abcdefgh12', 'bot:security', 'https://github.com/o/r/pull/61', 'codealong://todo/t-zzzzzzzz00', 'the lodash one'])).toBe(
      'codealong://session/claude:claude:k1 codealong://todo/t-abcdefgh12 codealong://schedule/s-abcdefgh12 codealong://bot/security https://github.com/o/r/pull/61 codealong://todo/t-zzzzzzzz00',
    );
    expect(aboutText(undefined)).toBe('');
  });

  it('finds a turn in its session by the start of its last words, as they read once drawn', () => {
    expect(landingWords('**One:** the [signing key](https://x) is due 12-27 and nothing starts it.\n\nMore.')).toBe('One: the signing key is due 12-27 and');
    expect(landingWords('\n- `npm test` passes')).toBe('npm test passes');
    expect(landingWords('  ')).toBeNull();
    expect(landingWords(null)).toBeNull();
  });

  it('shows a bot’s session in its panel, finding words there, and its conversation again', () => {
    expect(botViewOf('claude:c:k')).toEqual({ session: false });
    showBotSession('claude:c:k', 'One: the signing key');
    const shown = botViewOf('claude:c:k');
    expect(shown.session && shown.find?.words).toBe('One: the signing key');
    showBotSession('claude:c:k', 'One: the signing key');
    const again = botViewOf('claude:c:k');
    expect(again.session && shown.session && again.find!.n > shown.find!.n).toBe(true);
    showBotSession('claude:c:k');
    expect(botViewOf('claude:c:k')).toEqual({ session: true, find: null });
    showBotConversation('claude:c:k');
    expect(botViewOf('claude:c:k')).toEqual({ session: false });
  });
});
