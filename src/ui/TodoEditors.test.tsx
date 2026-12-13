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
