// @vitest-environment jsdom
import { act, engine, settle } from '../testing/dom';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, describe, expect, it } from 'vitest';
import * as fx from '../testing/fixtures';
import type { BotItem } from '../types';
import { BotNotes } from './BotNotes';

const PATH = '/Users/me/Library/Application Support/Codealong/bots/b-ops/notes.md';
const HOUR = 3600e3;
const ops = (over: Partial<BotItem> = {}) => fx.bot({ id: 'b-ops', name: 'Ops', folder: '/Users/me/projects/northwind-app', notes: PATH, notesAt: fx.NOW - 2 * HOUR, ...over });

let root: Root | null = null;
afterEach(() => {
  act(() => root?.unmount());
  root = null;
});

/** Its Notes tab on `bot`, and the way to show it again as the board has it later. */
async function notesOf(bot: BotItem) {
  const el = document.body.appendChild(document.createElement('div'));
  root = createRoot(el);
  const show = async (b: BotItem) => {
    act(() => root!.render(<BotNotes bot={b} now={fx.NOW} />));
    await settle();
  };
  await show(bot);
  return { el, show };
}

const press = (el: Element, words: string) => act(() => [...el.querySelectorAll('button')].find((b) => b.textContent?.trim() === words)!.click());

describe('a bot’s notes', () => {
  it('shows all of them as a document, and again as the bot writes them', async () => {
    let text = ['# Ops', ...Array.from({ length: 40 }, (_, i) => `- Duty ${i + 1}`)].join('\n');
    engine.answer('file_text', () => ({ kind: 'text', text, clipped: false }));
    const { el, show } = await notesOf(ops());
    expect(engine.sent('file_text')).toEqual([{ path: PATH, asked: false }]);
    expect(el.querySelectorAll('li')).toHaveLength(40);
    expect(el.textContent).not.toContain('# Ops');
    expect(el.querySelector('.ca-botnotes-head > span')?.textContent).toBe('Written 2h ago');

    // The board comes round often; only notes written since are read again.
    await show(ops({ n: 4 }));
    expect(engine.sent('file_text')).toHaveLength(1);
    text = '# Ops\n- One duty left';
    await show(ops({ notesAt: fx.NOW - HOUR }));
    expect([...el.querySelectorAll('li')].map((l) => l.textContent)).toEqual(['One duty left']);
    expect(el.querySelector('.ca-botnotes-head > span')?.textContent).toBe('Written 1h ago');
  });

  it('shows the file in the Finder and opens it in your editor, saying why one that’s gone doesn’t', async () => {
    engine.answer('file_text', { kind: 'text', text: 'All quiet.', clipped: false });
    const { el } = await notesOf(ops());
    press(el, 'Show in Finder');
    press(el, 'Open');
    await settle();
    expect(engine.sent('reveal_file')).toEqual([{ path: PATH }]);
    expect(engine.sent('edit_file')).toEqual([{ path: PATH, line: null }]);
    engine.answer('reveal_file', () => {
      throw 'notes.md isn’t there any more.';
    });
    press(el, 'Show in Finder');
    await settle();
    expect(el.querySelector('[role="alert"]')?.textContent).toBe('notes.md isn’t there any more.');
    // Trying again would read the notes, which are up, and not show the file.
    expect(el.textContent).not.toContain('Try again');
  });

  it('keeps the ways to the file when the notes can’t be read, and reads them again', async () => {
    let fixed = false;
    engine.answer('file_text', () => (fixed ? { kind: 'text', text: 'All quiet.', clipped: false } : { kind: 'binary' }));
    const { el } = await notesOf(ops());
    expect(el.querySelector('[role="alert"]')?.textContent).toBe('They aren’t text.');
    press(el, 'Show in Finder');
    await settle();
    expect(engine.sent('reveal_file')).toEqual([{ path: PATH }]);
    fixed = true;
    press(el, 'Try again');
    await settle();
    expect(el.querySelector('[role="alert"]')).toBeNull();
    expect(el.querySelector('.ca-botnotes-doc')?.textContent).toBe('All quiet.');
  });

  it('says so of a bot that has written none, with no file to show', async () => {
    const { el } = await notesOf(ops({ notesAt: undefined }));
    expect(el.textContent).toContain('No notes yet');
    expect(el.querySelectorAll('button')).toHaveLength(0);
    expect(engine.sent('file_text')).toEqual([]);
  });
});
