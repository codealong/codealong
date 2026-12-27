// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from '../testing/dom';
import { createRoot } from 'react-dom/client';
import type { PrBot } from '../types';
import { PrBotChip, PrBotFace, PrBots, prBotWords } from './PrBot';

const PR = { key: 'northwind/web#12' };
const ops: PrBot = { id: 'b-2', slug: 'ops', name: 'Ops', face: { emoji: '🛠️', name: 'Ops' } };

let cleanup: (() => void) | null = null;
afterEach(() => {
  cleanup?.();
  cleanup = null;
});

function mount(of: Record<string, PrBot> | undefined, onShow?: (id: string) => void): HTMLElement {
  const at = document.body.appendChild(document.createElement('div'));
  const root = createRoot(at);
  act(() =>
    root.render(
      <PrBots.Provider value={{ of, onShow }}>
        <PrBotChip pr={PR} />
        <PrBotFace pr={PR} />
      </PrBots.Provider>,
    ),
  );
  cleanup = () => {
    act(() => root.unmount());
    at.remove();
  };
  return at;
}

describe('the bot a PR is with', () => {
  it('says how the bot came to have it', () => {
    expect(prBotWords(ops)).toBe('With Ops: Ops or one of its helpers works on it, so it’s the bot that asks you about it');
    expect(prBotWords({ ...ops, handOver: 'ho-1', from: 'Lead' })).toBe('With Ops: Lead handed it to Ops, so it’s the bot that asks you about it');
    expect(prBotWords({ ...ops, handOver: 'ho-1' })).toContain('You handed it to Ops');
  });

  it('has the chip a dashboard’s bot has, with its handle, and a click shows the bot', () => {
    const onShow = vi.fn();
    const at = mount({ [PR.key]: ops }, onShow);
    const chip = at.querySelector<HTMLElement>('.ca-botchip')!;
    expect(chip.textContent).toContain('bot:ops');
    expect(chip.title).toContain('With Ops: ');
    act(() => chip.click());
    expect(onShow).toHaveBeenCalledWith('b-2');
    expect(at.querySelector('.ca-rowend-bot')?.getAttribute('aria-label')).toBe('Ops');
  });

  it('is nothing for a PR that’s no bot’s, or a board that doesn’t say', () => {
    expect(mount({ 'northwind/web#13': ops }).innerHTML).toBe('');
    cleanup?.();
    expect(mount(undefined).innerHTML).toBe('');
  });
});
