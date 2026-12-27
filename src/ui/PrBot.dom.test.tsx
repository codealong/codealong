// @vitest-environment jsdom
// @ts-expect-error no @types/node
import { readFileSync } from 'node:fs';
import { afterEach, describe, expect, it } from 'vitest';
import { act, engine } from '../testing/dom';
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

function mount(of: Record<string, PrBot> | undefined): HTMLElement {
  const at = document.body.appendChild(document.createElement('div'));
  const root = createRoot(at);
  act(() =>
    root.render(
      <PrBots.Provider value={of}>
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

  it('has the chip a dashboard’s bot has, with its handle, and a click shows the bot, session or none', () => {
    const at = mount({ [PR.key]: ops });
    const chip = at.querySelector<HTMLElement>('.ca-botchip')!;
    expect(chip.textContent).toContain('bot:ops');
    expect(chip.title).toContain('With Ops: ');
    act(() => chip.click());
    // By its id, which finds one with no session too: a stand-in's key is no session's.
    expect(engine.sent('show_main')).toEqual([{ reveal: { kind: 'bot', id: 'b-2' } }]);
  });

  it('says how the bot came to have it where you rest on its face, not the picture’s own name', () => {
    const at = mount({ [PR.key]: { ...ops, handOver: 'ho-1', from: 'Lead' } });
    const face = at.querySelector<HTMLElement>('.ca-rowend-bot')!;
    expect(face.getAttribute('aria-label')).toBe('Ops');
    expect(face.title).toContain('Lead handed it to Ops');
    // The emblem in each has a title of its own, which the pointer never reaches.
    expect(face.querySelector(':scope > .ca-emblem')).not.toBeNull();
    expect(at.querySelector('.ca-botchip > .ca-emblem')).not.toBeNull();
    const css = readFileSync('src/ui/RowEnd.css', 'utf8');
    expect(css).toMatch(/\.ca-rowend-bot > \.ca-emblem,\s*\.ca-botchip > \.ca-emblem \{\s*pointer-events: none;/);
  });

  it('is nothing for a PR that’s no bot’s, or a board that doesn’t say', () => {
    expect(mount({ 'northwind/web#13': ops }).innerHTML).toBe('');
    cleanup?.();
    expect(mount(undefined).innerHTML).toBe('');
  });
});
