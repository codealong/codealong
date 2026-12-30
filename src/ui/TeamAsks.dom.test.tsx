// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { createRoot } from 'react-dom/client';
import { act, engine, settle } from '../testing/dom';
import * as fx from '../testing/fixtures';
import type { AskDraft, PrItem, TeamAsk } from '../types';
import { TeamAsks, usePrAsks, type AsksLeft } from './TeamAsks';

const ask = (over: Partial<TeamAsk> = {}): TeamAsk => ({ id: 'q1', project: 'Northwind', from: 'Sam', text: 'Is the retry limit right?', at: fx.NOW - 60_000, ...over });

const draft = (over: Partial<AskDraft> = {}): AskDraft => ({ bot: 'b-1', name: 'Triage', at: fx.NOW - 30_000, text: 'Five is on purpose: `retry.rs` stops at the hour.', ...over });

function shown(over: Partial<PrItem>) {
  const onAnswer = vi.fn();
  const onEdit = vi.fn();
  const onDone = vi.fn();
  const report = { error: vi.fn(), info: vi.fn() };
  function Box({ pr }: { pr: PrItem }) {
    const asks = usePrAsks(pr, report, onDone as AsksLeft);
    return <TeamAsks pr={pr} asks={asks} now={fx.NOW} main={asks.asks.find((a) => a.draft?.text) ?? null} onAnswer={onAnswer} onEdit={onEdit} />;
  }
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  act(() => root.render(<Box pr={fx.prItem(over)} />));
  const button = (label: string) => [...el.querySelectorAll('button')].find((x) => x.textContent === label);
  const press = async (label: string) => {
    const b = button(label);
    if (!b) throw new Error(`no ${label}`);
    act(() => b.click());
    await settle();
  };
  return { el, onAnswer, onEdit, onDone, report, button, press, words: () => [...el.querySelectorAll('.ca-teamask')].map((x) => [x.querySelector('.ca-teamask-who')?.textContent, x.querySelector('.ca-teamask-text')?.textContent]) };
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

  it('stays on a PR that has a card to answer still', async () => {
    const card = ask({ id: 'q2', card: { questions: [] } });
    const s = shown({ teamAsks: [ask(), card] });
    await s.press('Done');
    expect(s.words()).toHaveLength(0);
    expect(s.onDone).not.toHaveBeenCalled();
    const seen = shown({ teamAsks: [ask(), { ...card, seenTo: true }] });
    await seen.press('Done');
    expect(seen.onDone).toHaveBeenCalledExactlyOnceWith('done');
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

  it('shows a bot’s draft as it would be posted, its note apart, and posts just those words', async () => {
    const sent: unknown[] = [];
    engine.answer('team_ask_reply', (args: unknown) => void sent.push(args));
    const s = shown({ key: 'northwind/shop#12', number: 12, teamAsks: [ask({ draft: draft({ note: 'I couldn’t check the provider’s docs.' }) })] });
    expect(s.el.querySelector('.ca-teamask-draft .ca-teamask-text')?.textContent).toBe('Five is on purpose: `retry.rs` stops at the hour.');
    expect(s.el.querySelector('.ca-teamask-note')?.textContent).toBe('Only for you: I couldn’t check the provider’s docs.');
    expect(s.button('Answer')).toBeUndefined();
    await s.press('Post reply');
    expect(sent).toEqual([{ id: 'q1', pr: 'northwind/shop#12', text: 'Five is on purpose: `retry.rs` stops at the hour.' }]);
    expect(s.words()).toEqual([]);
    expect(s.onDone).toHaveBeenCalledExactlyOnceWith('commented on');
    expect(s.report.info).toHaveBeenCalledWith('Replied to Sam’s agent on #12.');
  });

  it('answers one question with its draft and leaves the others', async () => {
    engine.answer('team_ask_reply', () => undefined);
    const s = shown({ teamAsks: [ask({ draft: draft() }), ask({ id: 'q2', text: 'And this?' })] });
    await s.press('Post reply');
    expect(s.words()).toEqual([['Sam’s agent asks', 'And this?']]);
    expect(s.onDone).not.toHaveBeenCalled();
  });

  it('keeps the draft, with why, when GitHub doesn’t take it, and posts it once at a time', async () => {
    let refuse: (why: string) => void = () => {};
    engine.answer('team_ask_reply', () => new Promise((_, no) => (refuse = no)));
    const s = shown({ teamAsks: [ask({ draft: draft() })] });
    await s.press('Post reply');
    expect(s.button('Posting…')?.disabled).toBe(true);
    expect(s.button('Done')?.disabled).toBe(true);
    refuse('Couldn’t comment on #12: gh isn’t signed in.');
    await settle();
    expect(s.el.querySelector('[role="alert"]')?.textContent).toContain('isn’t signed in');
    expect(s.button('Post reply')?.disabled).toBe(false);
    expect(s.onDone).not.toHaveBeenCalled();
  });

  it('puts a draft in the box to change', async () => {
    const s = shown({ teamAsks: [ask({ draft: draft() })] });
    await s.press('Edit');
    expect(s.onEdit).toHaveBeenCalledExactlyOnceWith('Five is on purpose: `retry.rs` stops at the hour.');
  });

  it('says a bot is on it, has no reply, or didn’t get to one, and takes your answer meanwhile', () => {
    const said = (over: Partial<AskDraft>) => {
      const s = shown({ teamAsks: [ask({ draft: draft({ text: undefined, ...over }) })] });
      expect(s.button('Answer')).toBeDefined();
      expect(s.button('Post reply')).toBeUndefined();
      return s.el.querySelector('.ca-teamask-drafting')?.textContent;
    };
    expect(said({ holds: true })).toBe('Triage is drafting a reply…');
    expect(said({ note: 'Only you know the release date.' })).toBe('Triage has no reply for you: Only you know the release date.');
    expect(said({})).toBe('Triage hasn’t drafted a reply yet');
  });
});
