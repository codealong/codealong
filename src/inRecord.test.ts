import { describe, expect, it } from 'vitest';
import { BY_CODEALONG, CODEALONG_HEADER_ENDS, CODEALONG_HEADER_OPENS, fromCodealong, settled, type Ahead, type View } from './aheadModel';
import { inBotConversation, inRecord, saysSame } from './inRecord';
import type { BotEntry, TranscriptItem } from './types';

const NOW = 1_790_200_000_000;
type Send = Extract<Ahead['change'], { kind: 'send' }>;
const send = (id: string, at: number, text: string, extra: Partial<Ahead> = {}, more: Partial<Send> = {}): Ahead => ({ id, at, doneAt: at, shownAt: null, change: { kind: 'send', key: 'a', text, working: true, starts: true, ...more }, ...extra });
const said = (kind: TranscriptItem['kind'], at: number, text = 'x', extra: Partial<TranscriptItem> = {}): TranscriptItem => ({ kind, at, text, failed: false, cursor: at, n: 0, ...extra });
const ids = (r: { showing: Ahead[]; found: { id: string; as: string | null }[] }) => ({ showing: r.showing.map((a) => a.id), found: r.found.map((f) => f.id) });

describe('inRecord', () => {
  it('finds each message in the record from when it was sent, in order', () => {
    const first = send('first', NOW, 'Fix the build');
    const second = send('second', NOW + 2_000, 'Also the docs');
    const items = [said('you', NOW - 60_000, 'Fix the build'), said('agent', NOW + 100), said('you', NOW + 300, 'Fix the build')];
    expect(inRecord([second, first], items)).toEqual({ showing: [second], found: [{ id: 'first', as: `${NOW + 300}:0` }] });
    // A message from Codealong to a Claude app session may be another session's in its record,
    // a note of it from a Mac before 2026-10-14.
    expect(ids(inRecord([second], [...items, said('peer', NOW + 2_500, 'Also the docs')])).found).toEqual(['second']);
    expect(ids(inRecord([second], [...items, said('note', NOW + 2_500, 'From another session: Also the docs')])).found).toEqual(['second']);
  });

  it('goes by what a message says before when it was sent, and by when alone where the record words it another way', () => {
    const items = [said('you', NOW + 100, 'Typed in its terminal meanwhile'), said('you', NOW + 200, 'Fix the build')];
    expect(inRecord([send('a', NOW, 'Fix the build')], items).found).toEqual([{ id: 'a', as: `${NOW + 200}:0` }]);
    expect(inRecord([send('a', NOW, 'Quite other words')], items).found).toEqual([{ id: 'a', as: `${NOW + 100}:0` }]);
  });

  it('shows a second message out of the queue until its own record, not the first one’s, is read', () => {
    // Two wait in the queue. The first goes in at a minute, the second at two, its record read
    // three seconds after.
    const step = (s: number, text: string) => said('you', NOW + s * 1000, text);
    let store = [send('first', NOW, 'Fix the build', { queuedAs: 'q1' }), send('second', NOW + 2_000, 'Then the docs', { queuedAs: 'q2' })];
    const claimed = new Set<string>();
    const shows: Record<number, string> = {};
    for (let s = 3; s <= 130; s++) {
      const now = NOW + s * 1000;
      const queued = [...(s < 60 ? ['q1'] : []), ...(s < 120 ? ['q2'] : [])];
      const items = [...(s >= 61 ? [step(60, 'Fix the build')] : []), ...(s >= 123 ? [step(120, 'Then the docs')] : [])];
      const view: View = { boardAt: now, find: () => ({ title: '', status: 'working', statusSince: NOW - 1, lastPromptAt: items[items.length - 1]?.at ?? 0, archived: false, asks: false, snoozedUntil: null, quiet: false, queuedAt: null, queued }) };
      store = store.flatMap((a) => settled(a, view, now) ?? []);
      const read = inRecord(store, items, (x) => claimed.has(x));
      for (const f of read.found) if (f.as) claimed.add(f.as);
      store = store.map((a) => ({ ...a, readAs: read.found.find((f) => f.id === a.id)?.as ?? a.readAs }));
      shows[s] = queued.includes('q2') ? 'queued' : read.showing.some((a) => a.id === 'second') ? 'sent' : items.length === 2 ? 'read' : 'nowhere';
    }
    expect([shows[119], shows[120], shows[122], shows[123], shows[130]]).toEqual(['queued', 'sent', 'sent', 'read', 'read']);
    expect(Object.values(shows)).not.toContain('nowhere');
  });

  it('leaves a step another message was read back as, though it says the same', () => {
    const yes = said('you', NOW + 5_000, 'Yes');
    expect(inRecord([send('b', NOW, 'Yes')], [yes], (step) => step === `${NOW + 5_000}:0`).found).toEqual([]);
    // Its own, which it was read back as before, stays its own.
    const read = send('a', NOW, 'Yes', { readAs: `${NOW + 5_000}:0` });
    expect(ids(inRecord([read, send('b', NOW + 1, 'Yes')], [yes]))).toEqual({ showing: ['b'], found: ['a'] });
  });

  it('never has one its harness still holds', () => {
    expect(ids(inRecord([send('a', NOW, 'Yes', { queued: true })], [said('you', NOW + 100, 'Yes')]))).toEqual({ showing: ['a'], found: [] });
  });

  it('lets one go once the agent has gone on well past it without it', () => {
    // A command its harness keeps nothing of.
    const compact = send('a', NOW, '/compact', { takenAt: NOW + 1_000 });
    expect(ids(inRecord([compact], [said('agent', NOW + 4_000)])).showing).toEqual(['a']);
    expect(inRecord([compact], [said('agent', NOW + 4_000), said('tool', NOW + 9_000)])).toEqual({ showing: [], found: [{ id: 'a', as: null }] });
    // One the session hasn't taken waits, whatever the agent does meanwhile.
    expect(ids(inRecord([send('a', NOW, 'Also the docs')], [said('tool', NOW + 90_000)])).showing).toEqual(['a']);
  });

  it('finds your answers to questions as the answers its record has, and nothing else', () => {
    const given = send('a', NOW, '', {}, { given: { answers: { 'Which region?': 'West' }, questions: [] } });
    const answers = said('result', NOW + 800, '', { answers: { 'Which region?': ['West'] } });
    expect(ids(inRecord([given], [said('you', NOW + 500, 'West'), said('result', NOW + 600)])).showing).toEqual(['a']);
    expect(inRecord([given], [said('you', NOW + 500, 'West'), answers]).found).toEqual([{ id: 'a', as: `${NOW + 800}:0` }]);
    // The words of a No are a message of yours there.
    expect(ids(inRecord([send('n', NOW, 'Use staging', {}, { given: 'words' })], [said('you', NOW + 500, 'Use staging')])).found).toEqual(['n']);
  });

  it('finds your answers to questions asked without waiting as the prompt Codex’s record has them as', () => {
    const asks = (question: string) => ({ question, header: null, options: [], multiSelect: false });
    const pick = (answers: Record<string, string | string[]>, ...questions: string[]) => send('a', NOW, '', {}, { given: { answers, questions: questions.map(asks) } });
    // As codex/aside.rs `shown` words them (its test has the same two).
    const two = pick({ 'Which color?': 'Blue', 'Anything else?\nSay so.': ' Ship it today ' }, 'Which color?', 'Anything else?\nSay so.');
    const shown = said('you', NOW + 500, '> Which color?\n\nBlue\n\n> Anything else? Say so.\n\nShip it today');
    expect(inRecord([two], [shown, said('agent', NOW + 1_800)])).toEqual({ showing: [], found: [{ id: 'a', as: `${NOW + 500}:0` }] });
    // Several picked of one question are joined, and one left unanswered is left out.
    const some = pick({ 'Which days?': ['Mon', 'Wed'] }, 'Which color?', 'Which days?');
    expect(ids(inRecord([some], [said('you', NOW + 500, '> Which days?\n\nMon, Wed')])).found).toEqual(['a']);
    // Codex cuts a long question.
    const long = 'Which of these should go first? '.repeat(40).trim();
    expect(ids(inRecord([pick({ [long]: 'Docs' }, long)], [said('you', NOW + 500, `> ${long.slice(0, 512)}\n\nDocs`)])).found).toEqual(['a']);
    // Not another answer, a prompt that only says the same, nor an answer from before.
    const blue = pick({ 'Which color?': 'Blue' }, 'Which color?');
    expect(ids(inRecord([blue], [said('you', NOW + 500, '> Which color?\n\nRed'), said('you', NOW + 600, 'Blue')])).showing).toEqual(['a']);
    expect(ids(inRecord([blue], [said('you', NOW - 60_000, '> Which color?\n\nBlue')])).showing).toEqual(['a']);
  });

  it('finds words written in place of picking an answer as the answer a hosted session keeps, or a prompt', () => {
    const words = send('w', NOW, 'Use the main repo', {}, { given: 'words' });
    const answers = (says: string) => said('result', NOW + 800, '', { answers: { 'What should I change?': [says], 'And where?': [says] } });
    expect(ids(inRecord([words], [answers('Use the main repo')]))).toEqual({ showing: [], found: ['w'] });
    // Answers given otherwise aren't it, nor is it theirs by when it was sent.
    expect(ids(inRecord([words], [answers('Phone only')])).showing).toEqual(['w']);
    expect(ids(inRecord([words], [answers('Phone only'), said('you', NOW + 900, 'Use the main repo')])).found).toEqual(['w']);
    // A prompt that says what an answer says is another message.
    expect(ids(inRecord([send('p', NOW, 'Use the main repo')], [answers('Use the main repo')])).showing).toEqual(['p']);
  });

  it('finds a prompt its record gives only the minute of', () => {
    const minute = Math.floor(NOW / 60_000) * 60_000;
    const sent = send('a', minute + 30_000, 'Fix the build');
    expect(ids(inRecord([sent], [said('you', minute, 'Fix the build')])).found).toEqual(['a']);
    // By its words alone: another prompt of that minute isn't it, nor one from the minute before.
    expect(ids(inRecord([sent], [said('you', minute, 'Then the docs')])).showing).toEqual(['a']);
    expect(ids(inRecord([sent], [said('you', minute - 60_000, 'Fix the build')])).showing).toEqual(['a']);
  });

  it('finds a message of Codealong’s own, sent into the turn, as Codealong’s, and only that', () => {
    // Its harness held it, and Send now sent it as it was held: its line first. The record has it
    // as Codealong's, so it went, rather than saying it may not have reached the session.
    const news = send('news', NOW, `${BY_CODEALONG} No session sent it either.\n\nOn your PR #7: ken approved it.`, {}, { starts: false, steers: 'q1' });
    const yours = send('yours', NOW + 100, 'Also the docs');
    const items = [said('agent', NOW - 5_000), said('codealong', NOW + 500, 'On your PR #7: ken approved it.')];
    expect(ids(inRecord([news, yours], items))).toEqual({ showing: ['yours'], found: ['news'] });
    // Nor does a prompt of yours stand for it.
    expect(ids(inRecord([news], [said('you', NOW + 500)]))).toEqual({ showing: ['news'], found: [] });
  });

  it('finds a message of Codealong’s own by its header line too', () => {
    const news = send('news', NOW, `${CODEALONG_HEADER_OPENS}PR news · ${CODEALONG_HEADER_ENDS}\nOn your PR #7: ken approved it.`, {}, { starts: false, steers: 'q1' });
    expect(ids(inRecord([news], [said('codealong', NOW + 500, 'On your PR #7: ken approved it.')]))).toEqual({ showing: [], found: ['news'] });
    // A prompt of yours that only starts as the header does is yours.
    expect(fromCodealong(`${CODEALONG_HEADER_OPENS}draft] notes for the PR`)).toBe(false);
  });
});

describe('saysSame', () => {
  it('has a message the same whatever its record did with its spaces, pictures and command mark', () => {
    expect(saysSame('Fix  the build\n\nthen the docs ', 'Fix the build\nthen the docs')).toBe(true);
    expect(saysSame('Look at this\n\n![shot.png](images/a.png)', 'Look at this ![image](images/b.png)')).toBe(true);
    expect(saysSame('![shot.png](images/a.png)', '![image](images/b.png)')).toBe(true);
    expect(saysSame('$review the PR', '/review the PR')).toBe(true);
    expect(saysSame('!npm test', '! npm test')).toBe(true);
    const long = 'Please go through every one of the failing checks and say';
    expect(saysSame(`${long} what each needs`, `${long} [...Truncated text #1 +90 lines...]`)).toBe(true);
    expect(saysSame('a long log pasted in', '[Pasted text #1 +30 lines]')).toBe(true);
  });

  it('tells short messages apart', () => {
    expect(saysSame('Yes', 'Yes, and the docs')).toBe(false);
    expect(saysSame('go', 'good')).toBe(false);
    expect(saysSame('![shot.png](images/a.png)', 'Fix the build')).toBe(false);
    expect(saysSame('Fix the build', '')).toBe(false);
  });
});

describe('inBotConversation', () => {
  const entry = (kind: BotEntry['kind'], at: number, more: Partial<BotEntry> = {}): BotEntry => ({ kind, at, ...more });
  const noted = [
    entry('you', 1_000, { text: 'First question' }),
    // Answers to a bot ask go through bot_answer, never matching reply-box sends.
    entry('you', 1_200, { text: 'Apply', replyTo: 'ask-1' }),
  ];

  it('finds a message by its words alone, so a quick follow-up isn’t the one before it', () => {
    expect(ids(inBotConversation([send('a1', 1_000, 'First question'), send('a2', 1_200, 'Second question')], noted))).toEqual({ showing: ['a2'], found: ['a1'] });
    expect(ids(inBotConversation([send('a3', 1_200, 'Apply')], noted))).toEqual({ showing: ['a3'], found: [] });
  });

  it('lets one go once a closing reply came well after it was taken, not on mid-turn along updates', () => {
    const taken = send('a', 1_000, '/compact', { takenAt: 1_500 });
    expect(ids(inBotConversation([taken], [entry('reply', 20_000, { text: 'Working on it.', along: 'update' })]))).toEqual({ showing: ['a'], found: [] });
    expect(ids(inBotConversation([taken], [entry('reply', 20_000, { text: 'Got it.', along: 'answer' })]))).toEqual({ showing: ['a'], found: [] });
    expect(ids(inBotConversation([taken], [entry('reply', 20_000, { text: 'Done.' })]))).toEqual({ showing: [], found: ['a'] });
  });
});
