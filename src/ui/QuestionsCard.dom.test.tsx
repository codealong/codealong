// @vitest-environment jsdom
import { act } from '../testing/dom';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createRoot, type Root } from 'react-dom/client';
import * as fx from '../testing/fixtures';
import { setCardHeight } from '../questionsBox';
import type { BotAsk, BotItem } from '../types';
import { BotAskOver } from './BotAsk';
import { QuestionsCard } from './QuestionsCard';

// The card of questions over a message box, dragged by its top edge (QuestionsCard.tsx). jsdom lays
// nothing out, so the card and its question are given heights: 400px, of which the question's 150.
let root: Root | null = null;
let host: HTMLDivElement;

beforeEach(() => {
  Element.prototype.setPointerCapture = () => {};
  vi.spyOn(HTMLElement.prototype, 'offsetHeight', 'get').mockImplementation(function (this: HTMLElement) {
    return this.classList.contains('ca-composer') ? 400 : this.classList.contains('ca-question-body') ? 150 : 0;
  });
  host = document.body.appendChild(document.createElement('div'));
  root = createRoot(host);
});
afterEach(() => {
  act(() => root?.unmount());
  host.remove();
  setCardHeight('claude:claude:checkout', 'ask-1', null);
  setCardHeight('b-sec', 'asks', null);
  vi.restoreAllMocks();
});

const render = (el: React.ReactElement) => act(() => root!.render(el));
const card = () => host.querySelector<HTMLElement>('.ca-composer.is-questions')!;
const grip = () => host.querySelector<HTMLElement>('.ca-questions-grip');
const height = () => card().style.getPropertyValue('--card-h');
const pointer = (type: string, clientY: number) => act(() => void grip()!.dispatchEvent(new MouseEvent(type, { bubbles: true, button: 0, clientY })));
function drag(by: number) {
  pointer('pointerdown', 500);
  pointer('pointermove', 500 - by);
  pointer('pointerup', 500 - by);
}

const questions = (ask: string, folded = false) => (
  <QuestionsCard owner="claude:claude:checkout" card={ask} folded={folded}>
    <div className="ca-question-body" style={{ flexShrink: 1, minHeight: '54px' }} />
  </QuestionsCard>
);

describe('the card of questions', () => {
  it('is as tall as its edge is dragged, and a double-click puts it back', () => {
    render(questions('ask-1'));
    expect(height()).toBe('');
    // A press that hardly moves is the start of a double-click.
    drag(2);
    expect(height()).toBe('');
    drag(120);
    expect(height()).toBe('520px');
    expect(card().classList.contains('is-dragged')).toBe(true);
    act(() => void grip()!.dispatchEvent(new MouseEvent('dblclick', { bubbles: true })));
    expect(height()).toBe('');
    expect(card().classList.contains('is-dragged')).toBe(false);
  });

  it('is dragged down no further than its question’s least, so its buttons stay in sight', () => {
    render(questions('ask-1'));
    drag(-390);
    expect(height()).toBe(`${400 - (150 - 54)}px`);
  });

  it('keeps its height minimized and through another session, and the next card comes at its usual one', () => {
    render(questions('ask-1'));
    drag(120);
    render(questions('ask-1', true));
    expect(grip()).toBeNull();
    expect(height()).toBe('');
    render(<p />);
    render(questions('ask-1'));
    expect(height()).toBe('520px');
    render(questions('ask-2'));
    expect(height()).toBe('');
  });
});

describe('a bot’s open asks', () => {
  const ask = (id: string, at: number): BotAsk => ({ id, at, title: id, questions: [{ question: `${id}?`, header: id, multiSelect: false, options: [{ label: 'Yes' }, { label: 'No' }] }] });
  const session = fx.session({ key: 'claude:claude:sec', bot: { id: 'b-sec', slug: 'security', name: 'Security', n: 14, current: true, paused: false } });
  const asks = (list: BotAsk[], choicesOnly = false) => <BotAskOver bot={{ id: 'b-sec', name: 'Security', asks: list } as unknown as BotItem} session={session} now={5000} choicesOnly={choicesOnly} />;

  it('are one card, as tall as it was dragged until none is left', () => {
    render(asks([ask('rotate', 1000), ask('waive', 2000)]));
    drag(100);
    expect(height()).toBe('500px');
    render(asks([ask('waive', 2000)]));
    expect(height()).toBe('500px');
    render(asks([]));
    render(asks([ask('merge', 3000)]));
    expect(height()).toBe('');
  });

  it('have no edge to drag in the bubble on the desktop', () => {
    render(asks([ask('rotate', 1000)], true));
    expect(card()).not.toBeNull();
    expect(grip()).toBeNull();
  });
});
