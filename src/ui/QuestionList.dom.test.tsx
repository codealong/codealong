// @vitest-environment jsdom
import { act, engine, settle } from '../testing/dom';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createRoot, type Root } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { botAskDraftKey, foldBotAsk, selectBotAsk } from '../botConversation';
import { answersDraft, readAnswers, readDraft, writeDraft, writtenAnswers } from '../drafts';
import * as fx from '../testing/fixtures';
import type { BotAsk, BotItem, Pending, Question, Session, TranscriptItem } from '../types';
import { BotAskOver } from './BotAsk';
import { RewindDialog } from './EditFrom';
import { QuestionList, QuestionSteps, useQuestionPicks } from './QuestionList';
import { Approval } from './SessionApproval';
import { Said, ToolLine } from './ThreadRows';

let root: Root | null = null;
let host: HTMLDivElement | null = null;

afterEach(() => {
  act(() => root?.unmount());
  host?.remove();
  root = null;
  host = null;
});

function mount(el: React.ReactElement): HTMLDivElement {
  host = document.body.appendChild(document.createElement('div'));
  root = createRoot(host);
  act(() => root!.render(el));
  return host;
}

// As agents write them: what was found in a paragraph, a list of what it covers, a link to look
// at, and choices whose descriptions carry marks and whose previews are drawn in characters.
const layout: Question = {
  question: 'Which layout should the **settings** page use?\n\nIt covers:\n- the account pane\n- the keys pane\n\nMock of each: https://example.com/mocks/northwind',
  header: 'Layout',
  options: [
    { label: 'Grid', description: 'Two **columns**, see https://example.com/grid', preview: '  ┌──┬──┐\n  │a │b │\n  └──┴──┘' },
    { label: 'List', description: 'One `column`', preview: '  ┌─────┐\n  │a    │\n  └─────┘' },
  ],
};

describe('a question’s words', () => {
  it('are Markdown: paragraphs, a list and a link to open', () => {
    const el = mount(<QuestionList questions={[layout]} />);
    const text = el.querySelector('.ca-question-text')!;
    expect(text.querySelectorAll(':scope > p')).toHaveLength(3);
    expect([...text.querySelectorAll('li')].map((li) => li.textContent)).toEqual(['the account pane', 'the keys pane']);
    expect(text.querySelector('strong')?.textContent).toBe('settings');
    expect(text.querySelector('a.ca-md-a')?.getAttribute('href')).toBe('https://example.com/mocks/northwind');
  });

  // A question without a header is named by its words: in the call's line, one line of them with
  // their marks drawn and links only words (the line is a button), and in your answers, all of
  // them as the box drew them. Both showed the marks as written (2026-12-15).
  const deploy: Question = {
    question: 'Include [#42](https://github.com/northwind/app/pull/42) in the deploy? It’s the **only pending change**.\n\nIt adds the `campaigns` table.',
    options: [{ label: 'Include it' }, { label: 'Leave it' }],
  };

  it('are one line in the call that asked them, and Markdown in your answers', () => {
    const el = mount(
      <>
        <ToolLine item={{ at: 1, kind: 'tool', text: 'AskUserQuestion', cursor: 1, n: 0, failed: false, id: 'q-deploy', questions: [deploy] }} state="done" />
        <Said item={{ at: 2, kind: 'result', text: '', cursor: 2, n: 0, failed: false, id: 'q-deploy', answers: { [deploy.question]: ['Include it'] } }} asked={[deploy]} now={0} who="You" />
      </>,
    );
    const line = el.querySelector('.ca-thread-toollabel')!;
    expect(line.textContent).toBe('Asks you · Include #42 in the deploy? It’s the only pending change. It adds the campaigns table.');
    expect(line.querySelector('strong')?.textContent).toBe('only pending change');
    expect(line.querySelector('code')?.textContent).toBe('campaigns');
    expect(line.querySelector('a')).toBeNull();
    const asked = el.querySelector('.ca-thread-answers .ca-thread-asked.is-question')!;
    expect(asked.querySelectorAll(':scope > p')).toHaveLength(2);
    expect(asked.querySelector('strong')?.textContent).toBe('only pending change');
    expect(asked.textContent).not.toContain('**');
    expect(asked.textContent).not.toContain('](');
    expect(el.querySelector('.ca-thread-answers .ca-thread-answer')?.textContent).toBe('Include it');
  });

  it('keep an image and a follow-up to their words in the call’s line, which is a button', () => {
    const shown: Question = { question: 'Does this read right? ![the mock](/Users/me/projects/northwind-app/mock.png) :codex-followup[Try it]{prompt="Try the mock"}', options: [{ label: 'Yes' }] };
    const el = mount(<ToolLine item={{ at: 1, kind: 'tool', text: 'AskUserQuestion', cursor: 1, n: 0, failed: false, id: 'q-mock', questions: [shown] }} state="done" />);
    const line = el.querySelector('.ca-thread-toollabel')!;
    expect(line.textContent).toBe('Asks you · Does this read right? the mock Try it');
    expect(line.querySelector('img, button')).toBeNull();
  });
});

describe('a choice in the list', () => {
  it('says what it is with its marks and links, and shows every preview while unanswered', () => {
    const el = mount(<QuestionList questions={[layout]} />);
    const grid = el.querySelectorAll('.ca-question-list li')[0];
    expect(grid.querySelector('.ca-question-desc strong')?.textContent).toBe('columns');
    expect(grid.querySelector('.ca-question-desc a')?.getAttribute('href')).toBe('https://example.com/grid');
    expect([...el.querySelectorAll('pre.ca-question-preview')].map((p) => p.textContent)).toEqual([layout.options[0].preview, layout.options[1].preview]);
  });

  it('shows only the picked choice’s preview once answered', () => {
    const el = mount(<QuestionList questions={[layout]} answers={{ [layout.question]: ['List'] }} />);
    expect([...el.querySelectorAll('pre.ca-question-preview')].map((p) => p.textContent)).toEqual([layout.options[1].preview]);
  });
});

function Steps({ questions }: { questions: Question[] }) {
  const picks = useQuestionPicks(questions, () => ({ picks: {}, own: {}, at: 0 }));
  return <QuestionSteps questions={questions} picks={picks} busy={false} onAnswer={() => {}} />;
}

describe('a choice to pick', () => {
  it('keeps its description’s marks but no link inside its button', () => {
    const el = mount(<Steps questions={[layout]} />);
    const grid = el.querySelectorAll('button.ca-question-choice')[0];
    expect(el.querySelector('.ca-question-text a.ca-md-a')).not.toBeNull();
    expect(grid.querySelector('.ca-question-desc strong')?.textContent).toBe('columns');
    expect(grid.querySelector('a')).toBeNull();
    expect(grid.querySelector('.ca-question-desc')?.textContent).toBe('Two columns, see https://example.com/grid');
  });

  it('shows its preview under it, outside the button, where a click doesn’t pick it', () => {
    const el = mount(<Steps questions={[layout]} />);
    const [grid, list] = [...el.querySelectorAll('button.ca-question-choice')];
    const previews = [...el.querySelectorAll('pre.ca-question-preview')];
    expect(previews.map((p) => p.textContent)).toEqual([layout.options[0].preview, layout.options[1].preview]);
    expect(previews.every((p) => !p.closest('button'))).toBe(true);
    expect(grid.nextElementSibling).toBe(previews[0]);
    expect(list.nextElementSibling).toBe(previews[1]);
    act(() => (previews[1] as HTMLElement).click());
    expect(list.getAttribute('aria-checked')).toBe('false');
    act(() => (list as HTMLElement).click());
    expect(list.getAttribute('aria-checked')).toBe('true');
    expect(engine.sent('session_answer')).toHaveLength(0);
  });
});

// A question's words are Markdown, whose full paths written as code open their file once the
// engine says it's there. A session on another device names files on that device: nothing is
// looked up on this one, in the box that answers it, the one that shows it answered elsewhere, or
// Rewind's.
describe('a path in a question', () => {
  const asking = (path: string): Question => ({ question: `Sign off \`${path}\` as rendered?`, options: [{ label: 'Yes' }, { label: 'Not yet' }] });
  const pending = (q: Question, cannot: string | null = null): Pending => ({ id: 'ask-path', label: `Asks you · ${q.question}`, input: null, cannot, questions: [q] }) as Pending;
  const looked = (path: string) => engine.sent('path_kinds').some((a) => (a.paths as string[]).includes(path));
  const approval = (s: Session) => <Approval session={s} terminal="Ghostty" onOpen={() => {}} />;

  it('is looked up for a session on this Mac', async () => {
    const path = '/Users/me/projects/northwind-app/report-local.pdf';
    engine.answer('session_pending', () => pending(asking(path)));
    engine.answer('path_kinds', (a: { paths: string[] }) => a.paths.map(() => 'file'));
    const el = mount(approval(fx.session({ key: 'claude:claude:local-ask', status: 'needs' })));
    await settle();
    await settle();
    expect(el.querySelector('.ca-question-text code')?.textContent).toBe(path);
    expect(looked(path)).toBe(true);
  });

  it('isn’t, for a session on another device, in the box that answers it', async () => {
    const path = '/Users/me/projects/northwind-app/report-away.pdf';
    engine.answer('session_pending', () => pending(asking(path)));
    const el = mount(approval(fx.session({ key: '@kestrel:claude:claude:away-ask', status: 'needs' })));
    await settle();
    await settle();
    expect(el.querySelector('.ca-question-text code')?.textContent).toBe(path);
    expect(looked(path)).toBe(false);
  });

  it('isn’t, for a session on another device, in the list answered where it runs', async () => {
    const path = '/Users/me/projects/northwind-app/report-elsewhere.pdf';
    engine.answer('session_pending', () => pending(asking(path), 'Answer it in its terminal'));
    const el = mount(approval(fx.session({ key: '@kestrel:claude:claude:elsewhere-ask', status: 'needs' })));
    await settle();
    await settle();
    expect(el.querySelector('.ca-questions .ca-question-text code')?.textContent).toBe(path);
    expect(looked(path)).toBe(false);
  });

  it('isn’t, for a session on another device, in Rewind', async () => {
    const path = '/Users/me/projects/northwind-app/report-rewind.pdf';
    const s = fx.session({ key: '@kestrel:claude:claude:rewind-ask' });
    const answered: TranscriptItem = { at: 1, kind: 'result', text: 'Yes', cursor: 10, n: 0, failed: false, answers: { [asking(path).question]: ['Yes'] } };
    mount(<RewindDialog session={s} answered={answered} questions={[asking(path)]} onRewind={() => {}} onClose={() => {}} />);
    await settle();
    expect(document.querySelector('.ca-question-text code')?.textContent).toBe(path);
    expect(looked(path)).toBe(false);
  });
});

// Two windows open on the same ask (e.g. Queue in the main window and a hidden Waiting window)
// share localStorage through `useQuestionDraftSync`. Inbound `storage` events must update local
// state silently without ever writing back to localStorage, or staggered/throttled updates in one
// window overwrite what the user is typing in the other (2026-12-28).
describe('cross-window question draft sync', () => {
  const storageKey = (draft: string) => `codealong.draft.${draft}`;
  const storedPayload = (text: string) => JSON.stringify({ text, at: 1000 });
  const dispatchFromOtherWindow = (draft: string, text: string | null) => {
    const key = storageKey(draft);
    const newValue = text ? storedPayload(text) : null;
    if (newValue !== null) localStorage.setItem(key, newValue);
    else localStorage.removeItem(key);
    window.dispatchEvent(new StorageEvent('storage', { key, newValue }));
  };

  afterEach(() => {
    vi.restoreAllMocks();
    foldBotAsk('b-watch', false);
    selectBotAsk('b-watch', null);
    writeDraft(botAskDraftKey('b-watch', 'ask-sync'), '');
    writeDraft(answersDraft('claude:claude:sync-ask'), '');
  });

  it('never writes back to localStorage on inbound storage events, even across rapid staggered keystrokes', async () => {
    const qText = 'Archive the finished sessions?';
    const ask: BotAsk = {
      id: 'ask-sync',
      at: 2000,
      title: 'Archive idle sessions: needs your click',
      questions: [
        {
          question: qText,
          header: 'Old sessions',
          multiSelect: false,
          options: [{ label: 'Archive ready sessions' }, { label: 'Keep open' }],
        },
      ],
      archive: {
        option: 'Archive ready sessions',
        sessions: [
          { key: 'claude:claude:s1', title: 'Session 1', at: 1000 },
          { key: 'claude:claude:s2', title: 'Session 2', at: 1000 },
        ],
      },
    };
    const botSession = fx.session({
      key: 'claude:claude:watch',
      bot: { id: 'b-watch', slug: 'watch', name: 'Watch', n: 1, current: true, paused: false },
    });
    const bot = { id: 'b-watch', name: 'Watch', asks: [ask] } as unknown as BotItem;
    const draft = botAskDraftKey('b-watch', 'ask-sync');

    const el = mount(<BotAskOver bot={bot} session={botSession} now={5000} />);
    await settle();

    const setSpy = vi.spyOn(Storage.prototype, 'setItem');
    const removeSpy = vi.spyOn(Storage.prototype, 'removeItem');
    const draftOf = (words: string) => writtenAnswers({ call: 'ask-sync', picks: { [qText]: [] }, own: { [qText]: words }, at: 0 });

    // Deliver two inbound storage events without letting passive effects flush in between,
    // reproducing a throttled/hidden second window receiving keystrokes from the active window.
    const key = storageKey(draft);
    const v1 = draftOf('I');
    const v2 = draftOf('I ');
    const v3 = draftOf('I tried');
    localStorage.setItem(key, storedPayload(v1));
    localStorage.setItem(key, storedPayload(v2));
    localStorage.setItem(key, storedPayload(v3));
    setSpy.mockClear();
    removeSpy.mockClear();

    // Fire v1 inside flushSync (committing render #1 while passive effects stay queued), then
    // deliver v2 before passive effects flush — reproducing a throttled/hidden second window
    // receiving consecutive keystrokes from the active window.
    act(() => {
      flushSync(() => {
        window.dispatchEvent(new StorageEvent('storage', { key, newValue: storedPayload(v1) }));
      });
      window.dispatchEvent(new StorageEvent('storage', { key, newValue: storedPayload(v2) }));
    });
    expect(setSpy).not.toHaveBeenCalled();
    expect(removeSpy).not.toHaveBeenCalled();
    expect(readAnswers(readDraft(draft), 'ask-sync')?.own[qText]).toBe('I tried');

    act(() => {
      window.dispatchEvent(new StorageEvent('storage', { key, newValue: storedPayload(v3) }));
    });
    expect(setSpy).not.toHaveBeenCalled();
    expect(removeSpy).not.toHaveBeenCalled();
    expect(el.querySelector<HTMLInputElement>('.ca-question-own')?.value).toBe('I tried');

    // Editing locally in this window AFTER syncing from another window writes both the synced
    // text and the new local edit (unchecking a session).
    act(() => el.querySelectorAll<HTMLElement>('.ca-askarchive-row .ca-checkbox-face')[1].click());
    expect(setSpy).toHaveBeenCalledTimes(1);
    const saved = readAnswers(readDraft(draft), 'ask-sync');
    expect(saved?.own[qText]).toBe('I tried');
    expect(saved?.unchecked).toEqual(['claude:claude:s2']);
  });

  it('clears a prior call’s leftover draft on mount and prunes dropped options without losing typed words', async () => {
    const q1: Question = { question: 'Which color?', header: 'Color', options: [{ label: 'Red' }, { label: 'Blue' }] };
    const q2: Question = { question: 'Which days?', header: 'Days', options: [{ label: 'Mon' }, { label: 'Tue' }], multiSelect: true };
    const s = fx.session({ key: 'claude:claude:sync-ask', status: 'needs' });
    const draft = answersDraft(s.key);
    writeDraft(draft, writtenAnswers({ call: 'old-call', picks: { 'Which color?': ['Red'] }, own: {}, at: 0 }));

    let pending: Pending = { id: 'new-call', label: 'Asks you · Which color?', input: null, cannot: null, questions: [q1, q2] } as Pending;
    engine.answer('session_pending', () => pending);

    const el = mount(<Approval session={s} terminal="Ghostty" onOpen={() => {}} />);
    await settle();
    await settle();
    // Stale draft from old-call is cleared once new-call mounts.
    expect(readDraft(draft)).toBe('');

    // Pick Red on q1 (advances to q2), then type on q2.
    act(() => el.querySelectorAll<HTMLButtonElement>('.ca-question-choice')[0].click());
    const own = el.querySelector<HTMLInputElement>('.ca-question-own')!;
    act(() => {
      const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!;
      set.call(own, 'mornings only');
      own.dispatchEvent(new Event('input', { bubbles: true }));
    });
    expect(readAnswers(readDraft(draft), 'new-call')).toEqual({
      call: 'new-call',
      picks: { 'Which color?': ['Red'], 'Which days?': [] },
      own: { 'Which color?': '', 'Which days?': 'mornings only' },
      at: 1,
    });

    // Update q1's choices so Red is no longer offered: stored draft drops Red while keeping typed words.
    pending = { ...pending, questions: [{ ...q1, options: [{ label: 'Green' }] }, q2] };
    act(() => root!.render(<Approval session={{ ...s, lastActivity: s.lastActivity + 1 }} terminal="Ghostty" onOpen={() => {}} />));
    await settle();
    await settle();
    expect(readAnswers(readDraft(draft), 'new-call')).toEqual({
      call: 'new-call',
      picks: { 'Which days?': [] },
      own: { 'Which color?': '', 'Which days?': 'mornings only' },
      at: 1,
    });
  });

  it('never clobbers another window’s draft when local choices or step bounds differ on inbound sync', async () => {
    const q1: Question = { question: 'Which color?', header: 'Color', options: [{ label: 'Red' }] };
    const s = fx.session({ key: 'claude:claude:sync-ask', status: 'needs' });
    const draft = answersDraft(s.key);
    engine.answer('session_pending', () => ({ id: 'call-1', label: 'Asks you · Which color?', input: null, cannot: null, questions: [q1] }) as Pending);

    const el = mount(<Approval session={s} terminal="Ghostty" onOpen={() => {}} />);
    await settle();
    await settle();

    // Another window has a newer option ('Blue'), a higher step (at: 1), and archive exclusions.
    const remote = writtenAnswers({ call: 'call-1', picks: { 'Which color?': ['Blue'] }, own: { 'Which color?': 'keep me' }, at: 1, unchecked: ['claude:claude:x'] });
    const setSpy = vi.spyOn(Storage.prototype, 'setItem');
    const removeSpy = vi.spyOn(Storage.prototype, 'removeItem');
    localStorage.setItem(storageKey(draft), storedPayload(remote));
    setSpy.mockClear();
    removeSpy.mockClear();

    act(() => {
      window.dispatchEvent(new StorageEvent('storage', { key: storageKey(draft), newValue: storedPayload(remote) }));
    });
    expect(setSpy).not.toHaveBeenCalled();
    expect(removeSpy).not.toHaveBeenCalled();
    expect(readDraft(draft)).toBe(remote);
    expect(el.querySelector<HTMLInputElement>('.ca-question-own')?.value).toBe('keep me');

    // Clearing the draft in another window empties local state without writing back either.
    act(() => dispatchFromOtherWindow(draft, null));
    expect(el.querySelector<HTMLInputElement>('.ca-question-own')?.value).toBe('');
    expect(readDraft(draft)).toBe('');
  });
});
