// @vitest-environment jsdom
import { afterEach, expect, it, vi } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createRoot } from 'react-dom/client';
import { TitleField } from './TodoPanel';
import { DescriptionEditor, descriptionLine } from './DescriptionEditor';

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it.each(['title', 'description'])('a focused todo %s leaves phone changes alone and saves what you type', (field) => {
  vi.useFakeTimers();
  vi.stubGlobal('ResizeObserver', class { observe() {} disconnect() {} });
  const root = createRoot(document.body.appendChild(document.createElement('div')));
  const save = vi.fn();
  const show = (value: string) => act(() => root.render(field === 'title'
    ? <TitleField value={value} onSave={save} />
    : <DescriptionEditor value={value} onSave={save} onError={vi.fn()} />));
  try {
    show('Before');
    if (field === 'description') act(() => document.querySelector<HTMLElement>('.ca-desc-view')!.click());
    const area = document.querySelector('textarea')!;
    act(() => area.focus());
    show('From the phone');
    act(() => { vi.advanceTimersByTime(1000); });
    expect(area.value).toBe('From the phone');
    expect(save).not.toHaveBeenCalled();
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.set!.call(area, 'Typed here');
      area.dispatchEvent(new Event('input', { bubbles: true }));
    });
    act(() => { vi.advanceTimersByTime(1000); });
    expect(save).toHaveBeenCalledWith('Typed here');
    show('Typed here');
    show('Another edit');
    act(() => area.blur());
    expect(save).toHaveBeenCalledTimes(1);
  } finally {
    act(() => root.unmount());
  }
});

it('draws a todo description as Markdown, kept as typed, and a selection in it isn’t a click to edit', () => {
  vi.stubGlobal('ResizeObserver', class { observe() {} disconnect() {} });
  const root = createRoot(document.body.appendChild(document.createElement('div')));
  const text = ['## Problem', 'The `graphql-env.d.ts` files conflict.', 'Every time.', '', '## Done when', '- It merges cleanly', '- **Typecheck** passes'].join('\n');
  try {
    act(() => root.render(<DescriptionEditor value={text} onSave={vi.fn()} onError={vi.fn()} />));
    const view = document.querySelector<HTMLElement>('.ca-desc-view')!;
    expect([...view.querySelectorAll('.ca-md-h')].map((h) => h.textContent)).toEqual(['Problem', 'Done when']);
    expect([...view.querySelectorAll('li')].map((li) => li.textContent)).toEqual(['It merges cleanly', 'Typecheck passes']);
    expect(view.querySelector('code')?.textContent).toBe('graphql-env.d.ts');
    expect(view.querySelector('strong')?.textContent).toBe('Typecheck');
    expect(view.textContent).not.toMatch(/##|\*\*|`/);
    // Its lines stay as typed, as a prompt's do.
    expect(view.querySelector('.ca-md.is-written')).not.toBeNull();

    const words = view.querySelector('code')!.firstChild!;
    act(() => window.getSelection()!.setBaseAndExtent(words, 0, words, 8));
    act(() => view.click());
    expect(document.querySelector('textarea')).toBeNull();
    act(() => window.getSelection()!.removeAllRanges());
    act(() => view.click());
    expect(document.querySelector('textarea')).not.toBeNull();
  } finally {
    act(() => root.unmount());
  }
});

it('leaves the controls a description draws to themselves: its file preview, carousel and Copy', async () => {
  vi.stubGlobal('ResizeObserver', class { observe() {} disconnect() {} });
  const NOTES = '/Users/me/projects/northwind-app/notes.md';
  engine.answer('path_kinds', (args: Record<string, unknown>) => (args.paths as string[]).map((p) => (p === NOTES ? 'file' : null)));
  engine.answer('your_editor', () => ({ id: 'zed', name: 'Zed' }));
  engine.answer('file_look', () => [{ path: NOTES, shown: NOTES, name: 'notes.md', kind: 'file', size: 24, changed: 1 }]);
  engine.answer('file_text', () => ({ kind: 'text', text: '# Notes\n\nWhat we found.', clipped: false }));
  const root = createRoot(document.body.appendChild(document.createElement('div')));
  const text = [`See [notes.md](file://${NOTES}).`, '', '```carousel', 'One', '<!-- slide -->', 'Two', '```', '', '```sh', 'yarn nx run web:codegen', '```'].join('\n');
  const editing = () => document.querySelector('textarea') !== null;
  try {
    act(() => root.render(<DescriptionEditor value={text} onSave={vi.fn()} onError={vi.fn()} />));
    await settle();
    await settle();
    const view = document.querySelector<HTMLElement>('.ca-desc-view')!;

    // The file's preview is a dialog on a portal, whose clicks React brings back up to the view.
    act(() => view.querySelector<HTMLElement>('a.ca-md-a')!.click());
    await settle();
    await settle();
    const dialog = document.querySelector<HTMLElement>('.ca-dialog.ca-fileview')!;
    expect(dialog.querySelector('.ca-fileview-doc .ca-md-h')?.textContent).toBe('Notes');
    act(() => dialog.querySelector<HTMLElement>('.ca-fileview-doc p')!.click());
    expect(editing()).toBe(false);
    act(() => [...dialog.querySelectorAll('button')].find((b) => b.ariaLabel === 'Close')!.click());
    expect(document.querySelector('.ca-fileview')).toBeNull();
    expect(editing()).toBe(false);

    // A carousel's arrows turn its slides.
    act(() => view.querySelector<HTMLElement>('button[aria-label="Next slide"]')!.click());
    expect(view.querySelector('.ca-md-carousel-head')?.textContent).toContain('Slide 2 of 2');
    expect(editing()).toBe(false);

    // Enter on a code block's Copy is the button's, and on the view itself edits.
    const copy = view.querySelector<HTMLElement>('.ca-codeblock button')!;
    const enter = () => new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true });
    const onCopy = enter();
    act(() => void copy.dispatchEvent(onCopy));
    expect(onCopy.defaultPrevented).toBe(false);
    expect(editing()).toBe(false);
    act(() => void view.dispatchEvent(enter()));
    expect(editing()).toBe(true);
  } finally {
    act(() => root.unmount());
  }
});

it('reads a Markdown description as one line, as it shows drawn', () => {
  const text = [
    'Approved on 2026-12-15.',
    '',
    '## Problem',
    '`graphql-env.d.ts` puts **each type** on one line, see [the PR](https://github.com/northwind/app/pull/87).',
    '',
    '```sh',
    'yarn nx run web:codegen',
    '```',
    '',
    '- the `tada` target',
    '  * nested, with __emphasis__',
    '1. Regenerate twice',
    '2) Typecheck',
    '> A quote',
    '![image](images/0123456789abcdef.png)',
    '[crash.log](files/fedcba9876543210/crash.log)',
  ].join('\n');
  expect(descriptionLine(text, 400)).toBe(
    'Approved on 2026-12-15. Problem graphql-env.d.ts puts each type on one line, see the PR. yarn nx run web:codegen the tada target nested, with emphasis Regenerate twice Typecheck A quote crash.log',
  );
  // Words that only look like marks stay: a PR number, a bold line, a negative number, a glob.
  expect(descriptionLine('#87 merged\n**Bold** line\n-1 left in apps/*')).toBe('#87 merged Bold line -1 left in apps/*');
  expect(descriptionLine('## Problem\nIt fails.', 11)).toBe('Problem It…');
});

it('keeps the code in a description’s line as written', () => {
  expect(descriptionLine('Change `handlers[key](event)` to `handlers[key](payload)`.')).toBe('Change handlers[key](event) to handlers[key](payload).');
  const text = ['## Change', '- swap the call:', '```diff', '- handlers[key](event)', '+ handlers[key](payload)', '```', '```sh', '# then', 'npm test', '```', '* done'].join('\n');
  expect(descriptionLine(text)).toBe('Change swap the call: - handlers[key](event) + handlers[key](payload) # then npm test done');
  // Code that looks like an image stays, in a line and in a block.
  expect(descriptionLine('Write `![alt](src)` for ![a picture](images/a.png)')).toBe('Write ![alt](src) for');
  expect(descriptionLine('```md\n![alt](src)\n```')).toBe('![alt](src)');
  // A link after a code block and before a code span reads as its words.
  expect(descriptionLine('```sh\nnpm test\n```\nSee [the PR](https://x/1) in `x`.')).toBe('npm test See the PR in x.');
});
