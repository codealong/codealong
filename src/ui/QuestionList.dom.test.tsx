// @vitest-environment jsdom
import { act, engine, settle } from '../testing/dom';
import { afterEach, describe, expect, it } from 'vitest';
import { createRoot, type Root } from 'react-dom/client';
import * as fx from '../testing/fixtures';
import type { Pending, Question, Session, TranscriptItem } from '../types';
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
