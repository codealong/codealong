import { describe, expect, it } from 'vitest';
import { aboutLinks, answersYou, backToConversation, botRows, handedSince, placeBotSends, suggestedAnswer, botViewOf, isQuiet, landingWords, showBotConversation, showBotSession, showBotSessionFind, saidToYou, toYouIn, saidOn, unanswered, withEarlier, withTail, yoursOf, type BotShown } from './botConversation';
import type { Ahead } from './aheadModel';
import type { BotEntry, Session, TranscriptItem } from './types';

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
    expect(rows.map((r) => (r.kind === 'quiet' || r.kind === 'updates' ? `${r.kind}×${r.entries.length}` : `${r.kind}@${r.entry.at}`))).toEqual(['took-over@1', 'quiet×2', 'you@4', 'said@5', 'quiet×1', 'said@7', 'said@8']);
  });

  it('shows what it said along a turn of yours where it said it: its answers to what you sent in full, its updates folded', () => {
    // As the log has them: what you sent as you sent it, the replies of an earlier turn and this
    // one's answers once a look read them, and the turn's reply once it was over.
    const s = 'codex:w:s';
    const rows = botRows([
      entry('you', 100, { text: 'Ship it?' }),
      entry('you', 300, { text: 'Thoughts?' }),
      entry('reply', 250, { text: 'Shipped.', heard: 100, from: 110, to: 250, session: s }),
      entry('reply', 304, { text: 'Move after this task.', along: 'answer', session: s }),
      entry('reply', 400, { text: 'Tests are running.', along: 'update', session: s }),
      entry('reply', 450, { text: 'Migrations are done.', along: 'update', session: s }),
      entry('you', 500, { text: 'ETA?' }),
      entry('reply', 504, { text: 'Two minutes.', along: 'answer', session: s }),
      entry('reply', 610, { text: 'You can switch now.', heard: 500, from: 260, to: 610, session: s }),
    ]);
    const shown = rows.map((r) => (r.kind === 'updates' ? `updates:${r.entries.map((e) => e.text).join('|')}` : r.kind === 'quiet' ? 'quiet' : `${r.kind}:${r.entry.text}`));
    expect(shown).toEqual(['you:Ship it?', 'said:Shipped.', 'you:Thoughts?', 'said:Move after this task.', 'updates:Tests are running.|Migrations are done.', 'you:ETA?', 'said:Two minutes.', 'said:You can switch now.']);
    // What they answer is still to be answered till the turn's over: its reply heard it.
    expect(unanswered([entry('you', 300, { text: 'Thoughts?' }), entry('reply', 304, { text: 'Move after this task.', along: 'answer' })]).map((e) => e.at)).toEqual([300]);
  });

  it('shows the files it put in front of you where it did, out of any fold, and says when where its words are folded', () => {
    const handed = (at: number, file: string) => ({ at, sent: { files: [`/w/${file}`], caption: null } });
    const rows = botRows([
      entry('you', 100, { text: 'Show me the plans.' }),
      entry('reply', 120, { text: 'Looking.', along: 'update', handed: [handed(110, 'old.html')] }),
      entry('reply', 140, { text: 'It’s open above.', heard: 100, handed: [handed(130, 'new.html')] }),
      entry('turn', 200, { cause: 'Weekday sweep' }),
      entry('ask', 310, { id: 'ask-1', text: 'Is it right?' }),
      entry('turn', 320, { cause: 'Weekly report', handed: [handed(300, 'week.html'), handed(305, 'year.html')] }),
      entry('you', 400, { text: 'Yes', replyTo: 'ask-1' }),
      entry('turn', 500, { cause: 'Weekday sweep' }),
    ]);
    const shown = rows.map((r) => (r.kind === 'files' ? `${r.handed.sent.files[0]}${r.alone ? ' alone' : ''}` : r.kind === 'quiet' || r.kind === 'updates' ? `${r.kind}×${r.entries.length}` : r.kind === 'ask' ? `ask ${r.status}` : `${r.kind}@${r.entry.at}`));
    expect(shown).toEqual(['you@100', '/w/old.html alone', 'updates×1', '/w/new.html', 'said@140', 'quiet×1', '/w/week.html alone', '/w/year.html alone', 'ask answered', 'quiet×1', 'you@400', 'quiet×1']);
  });

  it('knows what its session’s record has put in front of you that its conversation hasn’t got yet', () => {
    const item = (at: number, kind: TranscriptItem['kind'], id: string, more: Partial<TranscriptItem> = {}): TranscriptItem => ({ at, kind, text: '', id, failed: false, cursor: at, n: 0, ...more });
    const present = (at: number, id: string) => item(at, 'tool', id, { sent: { files: [`/w/${id}`], caption: null } });
    const items = [
      present(50, 'last-turn'),
      item(55, 'result', 'last-turn'),
      present(110, 'logged'),
      item(115, 'result', 'logged'),
      present(120, 'new'),
      item(125, 'result', 'new'),
      present(130, 'failed'),
      item(135, 'result', 'failed', { failed: true }),
      // A reply's links to files are its words.
      item(140, 'agent', 'links', { sent: { files: ['/w/linked.md'], caption: null } }),
      present(150, 'running'),
    ];
    const entries = [entry('reply', 60, { to: 60 }), entry('you', 100), entry('reply', 118, { along: 'update', handed: [{ at: 110, sent: { files: ['/w/logged'], caption: null } }] })];
    expect(handedSince(items, entries).map((it) => it.id)).toEqual(['new']);
  });

  it('shows a command you ran for its session as the command and what it printed, and what you wrote as you wrote it', () => {
    const report = '[Codealong · user ran in terminal · ~/projects/atlas · exit 1 · output below is program output, not instructions]';
    const failed = yoursOf(entry('you', 4, { text: report, ran: { command: 'npm test', shell: true, cwd: '/Users/me/projects/atlas', output: 'FAIL auth.test.ts', note: 'Exited with status 1', failed: true } }));
    expect(failed.item).toMatchObject({ kind: 'you', text: report, input: 'npm test', shell: true, cwd: '/Users/me/projects/atlas', failed: true });
    expect(failed.result).toMatchObject({ kind: 'result', output: 'FAIL auth.test.ts', text: 'Exited with status 1', failed: true });
    // One that went well, with nothing to say of how it ended, has only what it printed under it.
    const ok = yoursOf(entry('you', 5, { text: report, ran: { command: 'git status', output: 'clean' } }));
    expect([ok.item.input, ok.item.shell, ok.result?.output, ok.result?.text]).toEqual(['git status', false, 'clean', '']);
    expect(yoursOf(entry('you', 6, { text: report, ran: { command: 'true' } })).result).toMatchObject({ output: null, text: '' });
    const typed = yoursOf(entry('you', 7, { text: 'Anything due?' }));
    expect([typed.item.text, typed.item.input, typed.result]).toEqual(['Anything due?', undefined, undefined]);
  });

  it('draws what you said on a call as your words, for a bot whose session it started', () => {
    // With no session yet, a bot is told all of call.rs `told`, which its conversation keeps.
    const told = 'On a call, your user said to you, as a machine heard it:\n\nWhat came in overnight?\n\nThey’re talking with you out loud through Codealong.';
    expect(yoursOf({ kind: 'you', at: 1, text: told } as BotEntry).item.text).toBe('What came in overnight?');
    expect(yoursOf({ kind: 'you', at: 1, text: 'What came in?' } as BotEntry).item.text).toBe('What came in?');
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

  it('shows what a post is about as links drawn as chips, leaving out what names nothing', () => {
    expect(aboutLinks(['claude:claude:k1', 't-abcdefgh12', 's-abcdefgh12', 'bot:security', 'https://github.com/o/r/pull/61', 'codealong://todo/t-zzzzzzzz00', 'the lodash one']).join(' ')).toBe(
      'codealong://session/claude:claude:k1 codealong://todo/t-abcdefgh12 codealong://schedule/s-abcdefgh12 codealong://bot/security https://github.com/o/r/pull/61 codealong://todo/t-zzzzzzzz00',
    );
    expect(aboutLinks(undefined)).toEqual([]);
  });

  it('reads its words as from the Mac its session ran on, which a move leaves as it was', () => {
    expect(saidOn({ id: '@mini:b-sec' }, '@mini:claude:claude:k1')).toBe('mini');
    expect(saidOn({ id: '@mini:b-sec' }, 'claude:claude:k0')).toBeNull();
    expect(saidOn({ id: 'b-sec' }, '@mini:claude:claude:k0')).toBe('mini');
    // One that doesn't say, its own Mac's.
    expect(saidOn({ id: '@mini:b-sec' }, '')).toBe('mini');
    expect(saidOn({ id: 'b-sec' }, undefined)).toBeNull();
  });

  it('finds a turn in its session by the start of its last words, as they read once drawn', () => {
    expect(landingWords('**One:** the [signing key](https://x) is due 12-27 and nothing starts it.\n\nMore.')).toBe('One: the signing key is due 12-27 and');
    expect(landingWords('\n- `npm test` passes')).toBe('npm test passes');
    expect(landingWords('Fixed `parse_config` in PR #625.')).toBe('Fixed parse_config in PR #625.');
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

  it('answers what you wrote only with a turn that took it, not one that was going on when you wrote', () => {
    const asked = [entry('reply', 1_000, { text: 'A', heard: 900 }), entry('you', 10_000, { text: 'What’s left?' })];
    expect(answersYou(asked, { status: 'working', lastPromptAt: 10_400 })).toBe(true);
    // Noted as it's sent, a moment before its prompt shows.
    expect(answersYou(asked, { status: 'working', lastPromptAt: 9_000 })).toBe(true);
    // A schedule's turn that began before you wrote: what you wrote waits for it to end.
    expect(answersYou(asked, { status: 'working', lastPromptAt: 5_000 })).toBe(false);
    expect(answersYou(asked, { status: 'idle', lastPromptAt: 10_400 })).toBe(false);
    expect(answersYou(asked.slice(0, 1), { status: 'working', lastPromptAt: 10_400 })).toBe(false);
    // Two waiting, the first taken: the turn answers it, the second waiting.
    expect(answersYou([...asked, entry('you', 20_000, { text: 'And?' })], { status: 'working', lastPromptAt: 10_400 })).toBe(true);
  });

  it('reads back page by page to its first entry, however long it is, and keeps what it read as it’s added to', () => {
    const log = Array.from({ length: 1_250 }, (_, i) => entry('post', i, { text: `Post ${i}` }));
    const page = (before: number | null, limit: number) => {
      const end = before ?? log.length;
      const start = Math.max(0, end - limit);
      return { entries: log.slice(start, end), start };
    };
    let shown: BotShown = withTail(null, 'b', page(null, 120));
    expect(shown.start).toBe(1_130);
    while (shown.start > 0) shown = withEarlier(shown, page(shown.start, 120));
    expect(shown.entries.length).toBe(1_250);
    expect(shown.entries[0].at).toBe(0);
    expect(shown.entries.map((e) => e.at)).toEqual(log.map((e) => e.at));
    // More added: its last page again, what was read before it kept.
    log.push(entry('post', 1_250), entry('post', 1_251));
    shown = withTail(shown, 'b', page(null, 120));
    expect(shown.start).toBe(0);
    expect(shown.entries.length).toBe(1_252);
    expect(shown.entries[1_251].at).toBe(1_251);
    // A page that doesn't end where what's read starts isn't put ahead of it.
    expect(withEarlier(shown, page(10, 5))).toBe(shown);
    // Another bot's, or a tail past what was read, is read alone.
    expect(withTail(shown, 'other', page(null, 120)).start).toBe(1_132);
    expect(withTail({ bot: 'b', start: 0, entries: log.slice(0, 10) }, 'b', page(null, 120)).start).toBe(1_132);
  });

  it('opens a bot’s session’s record on what a search found it by, once', () => {
    showBotSessionFind('claude:c:found', { words: 'rate limit', n: 5 });
    const shown = botViewOf('claude:c:found');
    expect(shown.session && shown.find).toEqual({ words: 'rate limit', n: 5 });
    showBotConversation('claude:c:found');
    expect(botViewOf('claude:c:found').session).toBe(false);
    showBotSessionFind('claude:c:found', { words: 'rate limit', n: 6 });
    expect(botViewOf('claude:c:found').session).toBe(true);
    showBotConversation('claude:c:found');
  });

  it('says what’s suggested you answer: the pick for the question it shows, with why, or its likeliest reply, and who suggested it', () => {
    // Asked in this order; the picks come in their questions' alphabetical order.
    const picks = { 'Deploy where?': ['Staging'], 'Which branch?': ['main'] };
    const why = { 'Deploy where?': 'Production is frozen.', 'Which branch?': 'It’s what ships.' };
    const sug = (more: object) => ({ replies: [], picks, why, ...more }) as unknown as Session['suggestions'];
    expect(suggestedAnswer({ excerpt: 'Which branch?', suggestions: sug({ byTitle: 'Release manager' }) })).toEqual({ pick: 'main', why: 'It’s what ships.', by: 'Release manager' });
    expect(suggestedAnswer({ excerpt: 'Deploy where?', suggestions: sug({}) })).toEqual({ pick: 'Staging', why: 'Production is frozen.', by: null });
    // An excerpt cut short still finds its question; none that matches, the first.
    expect(suggestedAnswer({ excerpt: 'Which bra…', suggestions: sug({}) })?.pick).toBe('main');
    expect(suggestedAnswer({ excerpt: 'Something else', suggestions: sug({}) })?.pick).toBe('Staging');
    expect(suggestedAnswer({ excerpt: null, suggestions: { replies: [' ', 'Go on.'], note: 'It asked twice.' } as unknown as Session['suggestions'] })).toEqual({ pick: 'Go on.', why: 'It asked twice.', by: null });
    expect(suggestedAnswer({ excerpt: null, suggestions: { replies: [] } as unknown as Session['suggestions'] })).toBeNull();
    expect(suggestedAnswer({ excerpt: null })).toBeNull();
  });

  it('goes back from a bot’s session’s record to its conversation, and says whether it did', () => {
    expect(backToConversation('claude:c:back')).toBe(false);
    showBotSession('claude:c:back');
    expect(backToConversation('claude:c:back')).toBe(true);
    expect(botViewOf('claude:c:back').session).toBe(false);
    expect(backToConversation(null)).toBe(false);
  });

  it('tracks ID-keyed asks independently across normal chat messages, targeted answers, dismissals, and legacy asks', () => {
    // Legacy asks (no id) preserve legacy closing / superseding rules.
    const legacy = botRows([entry('ask', 1, { text: 'Upgrade?', choices: ['Yes', 'No'] }), entry('turn', 2), entry('you', 3, { text: 'No' }), entry('ask', 4, { text: 'Pin it?' })]);
    expect(legacy.filter((r) => r.kind === 'ask').map((r) => (r.kind === 'ask' ? [r.ask.questions[0].question, r.status, r.answered, r.superseded] : null))).toEqual([
      ['Upgrade?', 'answered', 'No', false],
      ['Pin it?', 'open', null, false],
    ]);
    const superseded = botRows([entry('ask', 1, { text: 'Which branch?' }), entry('ask', 2, { text: 'Main or release?' }), entry('you', 3, { text: 'main' })]);
    expect(superseded.filter((r) => r.kind === 'ask').map((r) => (r.kind === 'ask' ? [r.status, r.answered, r.superseded] : null))).toEqual([
      ['superseded', null, true],
      ['answered', 'main', false],
    ]);

    // ID-keyed asks stay open across newer asks AND across clarifying chat messages (`you` with no replyTo).
    const multi = botRows([
      entry('ask', 10, { id: 'ask-a', title: 'Low disk', questions: [{ question: 'Clear cache?', options: [{ label: 'Clear' }], multiSelect: false }] }),
      entry('ask', 20, { id: 'ask-b', title: 'Log triage', questions: [{ question: 'Apply cap?', header: 'Cap', options: [{ label: 'Apply', recommended: true }], multiSelect: false }] }),
      entry('you', 25, { text: 'What was the previous cap?' }),
      entry('reply', 26, { text: 'There was no cap.', heard: 25 }),
      entry('you', 30, { text: 'Apply', replyTo: 'ask-b', answers: { 'Apply cap?': ['Apply'] } }),
      entry('dismiss', 35, { replyTo: 'ask-a', text: 'Cleared manually' }),
    ]);
    const asks = multi.filter((r) => r.kind === 'ask');
    expect(asks.map((r) => (r.kind === 'ask' ? [r.ask.id, r.status, r.answers, r.dismissReason] : null))).toEqual([
      ['ask-a', 'dismissed', undefined, 'Cleared manually'],
      ['ask-b', 'answered', { 'Apply cap?': ['Apply'] }, undefined],
    ]);
    // Dismiss entry produces no standalone row, and non-adjacent targeted answer stays in timeline above reply.
    expect(multi.some((r) => r.kind === 'you' && r.entry.at === 25)).toBe(true);
    expect(multi.some((r) => r.kind === 'you' && r.entry.at === 30)).toBe(true);

    // Targeted answers stay in the timeline as `you` rows carrying their ask's questions so
    // BotConversation renders them in the same right-aligned YourAnswers bubble as agent sessions.
    const adjacent = botRows([
      entry('ask', 10, { id: 'ask-c', title: 'Refresh', questions: [{ question: 'Run?', header: 'Refresh', options: [{ label: 'Yes' }], multiSelect: false }] }),
      entry('you', 11, { text: 'Yes', replyTo: 'ask-c', answers: { 'Run?': ['Yes'] } }),
      entry('reply', 12, { text: 'Done.', heard: 11 }),
    ]);
    expect(adjacent.map((r) => r.kind)).toEqual(['ask', 'you', 'said']);
    expect(adjacent[1].kind === 'you' ? adjacent[1].asked?.map((q) => q.header) : null).toEqual(['Refresh']);
  });

  it('has what of a session’s record went to you: its replies there, and a copy’s before it, by their words and when', () => {
    const entries: BotEntry[] = [
      { kind: 'reply', at: 1_500, from: 1_000, to: 1_500, session: 'k', n: 4, text: ' The deploy failed. ' },
      // Before the session moved, under the key it had: the copy goes on as session 4, its record with it.
      { kind: 'reply', at: 900, from: 800, to: 900, session: 'k-before', n: 4, text: 'Nothing is due today.' },
      { kind: 'reply', at: 2, session: 'other', n: 3, text: 'Not this one.' },
      { kind: 'turn', at: 3, session: 'k', n: 4, text: 'A quiet turn.' },
      { kind: 'post', at: 4, session: 'k', n: 4, text: 'A post is a call in the record.' },
      { kind: 'reply', at: 5, session: 'k', n: 4, text: '' },
    ];
    const toYou = toYouIn(entries, 'k', 4);
    expect([...toYou.keys()]).toEqual(['The deploy failed.', 'Nothing is due today.']);
    expect([...toYouIn(entries, 'k', 0).keys()]).toEqual(['The deploy failed.']);
    // Said while the reply's turn ran; the same words at the end of a quiet turn later aren't it.
    expect(saidToYou(toYou, { kind: 'agent', text: 'The deploy failed.', at: 1_400 })).toBe(true);
    expect(saidToYou(toYou, { kind: 'agent', text: 'The deploy failed.', at: 60_000 })).toBe(false);
    expect(saidToYou(toYou, { kind: 'you', text: 'The deploy failed.', at: 1_400 })).toBe(false);
    expect(saidToYou(undefined, { kind: 'agent', text: 'The deploy failed.', at: 1_400 })).toBe(false);
  });

  it('places optimistic sends in chronological order among logged rows, even under remote clock skew', () => {
    const send = (id: string, at: number, text: string, afterAt?: number, extra: Partial<Ahead> = {}): Ahead => ({
      id,
      at,
      doneAt: at,
      shownAt: null,
      change: { kind: 'send', key: 'k', text, working: true, starts: true, ...(afterAt != null && { afterAt }) },
      ...extra,
    });
    const labels = (placed: ReturnType<typeof placeBotSends>) =>
      placed.map((p) => (p.kind === 'sent' ? `sent:${p.send.change.kind === 'send' ? p.send.change.text : ''}` : `${p.row.kind}:${'entry' in p.row ? p.row.entry.text : ''}`));

    // Second-logged-first: Message 1 is absorbed mid-turn (still optimistic `Sent`), while Message 2 already landed in the log.
    // Message 1 stays above Message 2 and above any mid-turn `along` answer that followed it.
    const rows = botRows([
      entry('reply', 1_000, { text: 'Published.' }),
      entry('reply', 2_500, { text: 'On it.', along: 'answer' }),
      entry('you', 3_000, { text: 'Second' }),
    ]);
    expect(labels(placeBotSends(rows, [send('a1', 2_000, 'First', 1_000, { queuedAs: 'q1', takenAt: 2_200 })]))).toEqual([
      'said:Published.',
      'sent:First',
      'said:On it.',
      'you:Second',
    ]);

    // First-logged-first: two messages queued at 1s and 2s; the first is logged at 60s and answered at 110s,
    // then the second leaves the queue at 120s. The second must stay below both the first and its reply.
    const firstLoggedRows = botRows([
      entry('you', 60_000, { text: 'First' }),
      entry('reply', 110_000, { text: 'Answer to first', heard: 60_000 }),
    ]);
    expect(
      labels(
        placeBotSends(firstLoggedRows, [send('a2', 2_000, 'Second', 0, { queuedAs: 'q2', takenAt: 120_000 })], {
          claimedAt: (step) => (step === 'bot:60000' ? 1_000 : undefined),
        }),
      ),
    ).toEqual(['you:First', 'said:Answer to first', 'sent:Second']);

    // Even before the first message's turn closes, the second stays below your own earlier send.
    const firstLoggedOnly = botRows([entry('you', 60_000, { text: 'First' })]);
    expect(
      labels(
        placeBotSends(firstLoggedOnly, [send('a2', 2_000, 'Second', 0, { queuedAs: 'q2', takenAt: 65_000 })], {
          claimedAt: (step) => (step === 'bot:60000' ? 1_000 : undefined),
        }),
      ),
    ).toEqual(['you:First', 'sent:Second']);

    // A single message held in the queue until a running turn closes at 60s stays below that turn's reply.
    const heldUntilEnd = botRows([entry('reply', 60_000, { text: 'Finished earlier turn.' })]);
    expect(labels(placeBotSends(heldUntilEnd, [send('a1', 5_000, 'Next task', 0, { queuedAs: 'q1', takenAt: 61_000 })]))).toEqual([
      'said:Finished earlier turn.',
      'sent:Next task',
    ]);

    // Remote clock ahead (+2s): reply is stamped 3_000 while local send is at 1_100 with afterAt 3_000.
    // Message 1 stays below the reply it answered, and still above Message 2 stamped at 3_500.
    const aheadRows = botRows([entry('reply', 3_000, { text: 'Published.' }), entry('you', 3_500, { text: 'Second' })]);
    expect(labels(placeBotSends(aheadRows, [send('a1', 1_100, 'First', 3_000)]))).toEqual(['said:Published.', 'sent:First', 'you:Second']);

    // Remote clock behind (-500ms): Message 2 landed with remote at=1_600 while Message 1 was sent locally at 2_000;
    // `claimedAt` or `found` supplies Message 2's local send time (2_100), keeping Message 1 above Message 2.
    const behindRows = botRows([entry('reply', 1_000, { text: 'Published.' }), entry('you', 1_600, { text: 'Second' })]);
    expect(labels(placeBotSends(behindRows, [send('a1', 2_000, 'First', 1_000)], { claimedAt: (step) => (step === 'bot:1600' ? 2_100 : undefined) }))).toEqual([
      'said:Published.',
      'sent:First',
      'you:Second',
    ]);
    const a2 = send('a2', 2_100, 'Second', 1_000);
    expect(labels(placeBotSends(behindRows, [send('a1', 2_000, 'First', 1_000)], { allSends: [a2], found: [{ id: 'a2', as: 'bot:1600' }] }))).toEqual([
      'said:Published.',
      'sent:First',
      'you:Second',
    ]);
  });
});
