// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createElement } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import * as fx from '../testing/fixtures';
import type { BotItem } from '../types';
import { BotAskOver } from './BotAsk';

// A bot's question to you over its session's card (BotAsk.tsx `BotAskOver`): there while it's open,
// for the bot's session now; an answer goes to the bot as yours, and the card says what it was.

let root: Root | null = null;
afterEach(() => act(() => root?.unmount()));

const ask = { at: 20, question: 'Upgrade to **v5** now?', choices: ['Upgrade', 'Wait'] };
const bot = { id: 'b-sec', name: 'Security', ask } as unknown as BotItem;
const now = fx.session({ key: 'claude:claude:sec', bot: { id: 'b-sec', slug: 'security', name: 'Security', n: 14, current: true, paused: false } });

function show(b: BotItem | undefined, session = now): HTMLElement {
  const host = document.body.appendChild(document.createElement('div'));
  root = createRoot(host);
  act(() => root!.render(createElement(BotAskOver, { bot: b, session })));
  return host;
}

describe('a bot’s question over its session’s card', () => {
  it('shows while it’s open, for the bot’s session now alone', () => {
    expect(show(bot).querySelector('.ca-botask')?.textContent).toContain('Security asks you');
    act(() => root?.unmount());
    expect(show({ ...bot, ask: undefined } as unknown as BotItem).querySelector('.ca-botask')).toBeNull();
    act(() => root?.unmount());
    expect(show(bot, { ...now, bot: { ...now.bot!, current: false } }).querySelector('.ca-botask')).toBeNull();
  });

  it('sends your answer, a choice or your own words, and then says what it was', async () => {
    const host = show(bot);
    const input = host.querySelector<HTMLInputElement>('.ca-botask-own input')!;
    act(() => {
      const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!;
      set.call(input, ' Wait for 5.1 ');
      input.dispatchEvent(new Event('input', { bubbles: true }));
    });
    act(() => host.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })));
    await settle();
    expect(engine.sent('bot_op')).toEqual([{ op: { op: 'answer', id: 'b-sec', at: 20, text: 'Wait for 5.1' }, face: null }]);
    expect(host.querySelector('.ca-botask.is-answered')?.textContent).toContain('You answered: Wait for 5.1');
  });
});
