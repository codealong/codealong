// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { createRoot } from 'react-dom/client';
import { act, engine, settle } from '../testing/dom';
import * as fx from '../testing/fixtures';
import type { PrItem, TeamAsk } from '../types';
import { TeamAsks } from './TeamAsks';

const ask = (over: Partial<TeamAsk> = {}): TeamAsk => ({ id: 'q1', project: 'Northwind', from: 'Sam', text: 'Is the retry limit right?', at: fx.NOW - 60_000, ...over });

function shown(over: Partial<PrItem>) {
  const onAnswer = vi.fn();
  const onDone = vi.fn();
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  act(() => root.render(<TeamAsks pr={fx.prItem(over)} now={fx.NOW} onAnswer={onAnswer} onDone={onDone} />));
  const press = async (label: string) => {
    const b = [...el.querySelectorAll('button')].find((x) => x.textContent === label);
    if (!b) throw new Error(`no ${label}`);
    act(() => b.click());
    await settle();
  };
  return { el, onAnswer, onDone, press, words: () => [...el.querySelectorAll('.ca-teamask')].map((x) => [x.querySelector('.ca-teamask-who')?.textContent, x.querySelector('.ca-teamask-text')?.textContent]) };
}

describe('what a teammate’s agent asks about a PR', () => {
  it('says an agent asks and shows its words as they are', () => {
    const s = shown({ teamAsks: [ask({ text: '**Ship** it? <b>now</b>' }), ask({ id: 'q2', bot: 'Triage', text: 'And this?' })] });
    expect(s.words()).toEqual([
      ['Sam’s agent asks', '**Ship** it? <b>now</b>'],
      ['Triage, Sam’s bot asks', 'And this?'],
    ]);
    expect(s.el.querySelector('b, strong')).toBeNull();
  });

  it('shows nothing without one, or once the PR has ended', () => {
    expect(shown({}).el.childElementCount).toBe(0);
    expect(shown({ teamAsks: [ask()], state: 'merged' }).el.childElementCount).toBe(0);
  });

  it('puts one away with Done, and says so once none is left', async () => {
    const put: unknown[] = [];
    engine.answer('team_asks_done', (args: unknown) => void put.push(args));
    const s = shown({ teamAsks: [ask(), ask({ id: 'q2', text: 'And this?' })] });
    await s.press('Done');
    expect(put).toEqual([{ ids: ['q1'] }]);
    expect(s.words()).toEqual([['Sam’s agent asks', 'And this?']]);
    expect(s.onDone).not.toHaveBeenCalled();
    await s.press('Done');
    expect(s.onDone).toHaveBeenCalledOnce();
  });

  it('brings one back, with why, when it couldn’t be put away', async () => {
    engine.answer('team_asks_done', () => Promise.reject('This computer has left that team.'));
    const s = shown({ teamAsks: [ask()] });
    await s.press('Done');
    expect(s.words()).toHaveLength(1);
    expect(s.el.querySelector('[role="alert"]')?.textContent).toBe('This computer has left that team.');
    expect(s.onDone).not.toHaveBeenCalled();
  });

  it('goes to the box to answer', async () => {
    const s = shown({ teamAsks: [ask()] });
    await s.press('Answer');
    expect(s.onAnswer).toHaveBeenCalledOnce();
  });
});
