// @vitest-environment jsdom
// What ⏎ comes to in an agent menu: the line it's on, after a level is stepped or a name is typed,
// asks for the model it says.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from '../testing/dom';
import { createElement, useState, type ReactElement } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { resumeChoice, type ResumePicks } from '../start';
import * as fx from '../testing/fixtures';
import type { StartAccount } from '../types';
import { AgentMenu, type AgentPick } from './AgentMenu';
import { SessionAgent } from './SessionAgent';

Element.prototype.scrollIntoView ??= () => {};

const PLACES: StartAccount['places'] = [{ place: 'codealong', label: 'Codealong' }, { place: 'terminal', label: 'Ghostty' }];
const work = fx.startAccount({ name: 'work', places: PLACES, defaultModel: 'opus', models: [{ id: 'fable', label: 'Fable 5.2' }, { id: 'opus', label: 'Opus 5.6' }] });
const codex = fx.startAccount({ name: 'codex', harness: 'codex', places: PLACES, resumes: ['codealong', 'terminal'], defaultModel: 'gpt-6-luna', models: [{ id: 'gpt-6-luna', label: 'GPT-6-Luna' }, { id: 'gpt-6.3-astra', label: 'GPT-6.3-Astra' }] });
const google = fx.startAccount({ name: 'google', harness: 'antigravity', places: PLACES, models: [{ id: 'gemini-neon-low', label: 'Gemini Neon (Low)' }, { id: 'gemini-neon-high', label: 'Gemini Neon (High)' }, { id: 'gemini-flash', label: 'Gemini Flash' }] });

let root: Root | null = null;
afterEach(() => {
  act(() => root?.unmount());
  root = null;
  document.body.replaceChildren();
});

/** Mounts it and opens its menu. */
function open(menu: ReactElement) {
  root = createRoot(document.body.appendChild(document.createElement('div')));
  act(() => root!.render(menu));
  act(() => document.querySelector<HTMLButtonElement>('.ca-modelmenu-chip')!.click());
}
const filter = () => document.querySelector<HTMLInputElement>('.ca-picker-filter')!;
const press = (key: string) => act(() => void filter().dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true })));
const type = (words: string) =>
  act(() => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(filter(), words);
    filter().dispatchEvent(new Event('input', { bubbles: true }));
  });
const lines = (of = '.ca-picker-opt') => Array.from(document.querySelectorAll(of), (o) => o.querySelector('.ca-picker-title')!.textContent);

/** An agent menu that keeps what's picked in it, as its forms do. */
function Kept({ from, picks }: { from: AgentPick; picks: (p: AgentPick) => void }) {
  const [value, setValue] = useState(from);
  const pick = (p: AgentPick) => {
    picks(p);
    setValue(p);
  };
  return createElement('div', { className: 'ca-composer-field' }, createElement(AgentMenu, { accounts: [work, google], usage: [], now: 0, value, title: 'Agent', onPick: pick }));
}

describe('⏎ in an agent menu', () => {
  it('stays on the line whose level → stepped', () => {
    const picks = vi.fn();
    open(createElement(Kept, { from: { account: 'google', model: 'gemini-neon-low', effort: null }, picks }));
    press('ArrowRight');
    expect(lines('.ca-picker-opt.is-on')).toEqual(['Gemini Neon']);
    press('Enter');
    expect(picks.mock.calls.map(([p]) => p)).toEqual([{ account: 'google', model: 'gemini-neon-high', effort: null }, { account: 'google', model: 'gemini-neon-high', effort: null }]);
  });

  it('asks for the default by name when its name is typed, not for Auto, which comes to it now', () => {
    const picks = vi.fn();
    open(createElement(Kept, { from: { account: 'google', model: 'gemini-flash', effort: null }, picks }));
    type('opus 5.6');
    expect(lines()).toEqual(['Opus 5.6', 'Auto']);
    press('Enter');
    expect(picks).toHaveBeenCalledExactlyOnceWith({ account: 'work', model: 'opus', effort: null });
  });

  it('moves a session that goes on in Codealong to its account’s default, asking for it by name', () => {
    const session = fx.session({ key: 'codex:codex:s1', harness: 'codex', account: 'codex', model: 'gpt-6.3-astra' });
    const none: ResumePicks = { agent: null, effort: null, place: null };
    const onPicks = vi.fn();
    const chosen = resumeChoice(codex, [], none, 'codealong', session.model);
    open(createElement('div', { className: 'ca-composer-field' }, createElement(SessionAgent, { session, account: codex, resume: { picks: none, chosen, onPicks }, onDone: () => {} })));
    expect(Array.from(document.querySelectorAll('.ca-picker-opt'), (o) => [o.querySelector('.ca-picker-title')!.textContent, o.querySelector('.ca-picker-detail')?.textContent, o.getAttribute('aria-selected')])).toEqual([
      ['GPT-6.3-Astra', 'Its model', 'true'],
      ['GPT-6-Luna', 'Default', 'false'],
    ]);
    type('luna');
    press('Enter');
    const picked = onPicks.mock.calls[0][0] as ResumePicks;
    expect(resumeChoice(codex, [], picked, 'codealong', session.model)).toMatchObject({ placeNow: 'codealong', modelNow: 'gpt-6-luna' });
  });
});
