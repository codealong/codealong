// @vitest-environment jsdom
import { act, engine } from '../testing/dom';
import { afterEach, describe, expect, it } from 'vitest';
import { createRoot, type Root } from 'react-dom/client';
import type { Question } from '../types';
import { QuestionList, QuestionSteps, useQuestionPicks } from './QuestionList';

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
