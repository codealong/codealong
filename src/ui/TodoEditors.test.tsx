// @vitest-environment jsdom
import { afterEach, expect, it, vi } from 'vitest';
import { act } from '../testing/dom';
import { createRoot } from 'react-dom/client';
import { TitleField } from './TodoPanel';
import { DescriptionEditor } from './DescriptionEditor';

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
