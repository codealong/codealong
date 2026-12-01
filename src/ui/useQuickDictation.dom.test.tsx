// @vitest-environment jsdom
import { createRef, useRef, useState } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useLatest } from '../latest';
import { act, engine, settle } from '../testing/dom';
import { useQuickDictation } from './useQuickDictation';

let root: Root | null = null;
afterEach(() => {
  if (root) act(() => root?.unmount());
  root = null;
  document.body.replaceChildren();
  vi.restoreAllMocks();
});

async function mount(opts: { shown?: boolean; folded?: boolean; openedToHear?: boolean; initialText?: string; listen?: boolean; onStart?: () => void; onListen?: () => void } = {}) {
  engine.window('quick');
  const setError = vi.fn();
  const setInfo = vi.fn();
  const inputRef = createRef<HTMLTextAreaElement>();
  let setShownExt: (v: boolean) => void = () => {};
  let setFoldedExt: (v: boolean) => void = () => {};
  let latestBoxText = '';
  let latestTalking = false;

  function Harness() {
    const [text, setText] = useState(opts.initialText ?? '');
    const [shown, setShown] = useState(opts.shown ?? true);
    const [folded, setFolded] = useState(opts.folded ?? false);
    setShownExt = setShown;
    setFoldedExt = setFolded;
    const textNow = useLatest(text);
    const attachedNow = useRef([]);
    const shownNow = useLatest(shown);
    const inSendToNow = useRef(false);
    const opensNow = useRef(1);
    const openedToHear = useRef(opts.openedToHear ?? false);
    const { talking, hearingHere, boxText } = useQuickDictation({
      input: inputRef,
      text,
      textNow,
      attachedNow,
      shown,
      shownNow,
      folded,
      inSendTo: false,
      inSendToNow,
      opens: 1,
      opensNow,
      openedToHear,
      listen: opts.listen ?? false,
      start: opts.onStart ?? (() => {}),
      listenToIt: opts.onListen ?? (() => {}),
      setError,
      setInfo,
    });
    latestBoxText = boxText;
    latestTalking = talking;
    return <textarea ref={inputRef} value={boxText} readOnly={!!hearingHere} onChange={(e) => setText(e.target.value)} />;
  }

  root = createRoot(document.body.appendChild(document.createElement('div')));
  act(() => root?.render(<Harness />));
  await settle();
  inputRef.current?.focus();
  return {
    input: () => inputRef.current!,
    boxText: () => latestBoxText,
    talking: () => latestTalking,
    setShown: (v: boolean) => act(() => setShownExt(v)),
    setFolded: (v: boolean) => act(() => setFoldedExt(v)),
    setError,
    setInfo,
  };
}

describe('useQuickDictation', () => {
  it('renders provisional words over the selection without mutating underlying text, and drops the press when hidden', async () => {
    const h = await mount({ initialText: 'hello world' });
    h.input().setSelectionRange(6, 11);
    act(() => engine.emitTo('quick', 'talk', { id: 3, phase: 'listening', to: 'looking', text: 'codealong', level: 0.4 }));
    expect(h.talking()).toBe(true);
    expect(h.boxText()).toBe('hello codealong');
    expect(h.input().readOnly).toBe(true);
    expect([h.input().selectionStart, h.input().selectionEnd]).toEqual([6, 15]);

    // Hiding the panel drops the active press by its id and restores the original text.
    h.setShown(false);
    await settle();
    expect(h.boxText()).toBe('hello world');
    expect(engine.calls.some((c) => c.cmd === 'talk' && c.args.on === false && c.args.drop === 3)).toBe(true);
  });

  it('hides the panel when opened only to hear and nothing was said', async () => {
    await mount({ openedToHear: true });
    act(() => engine.emitTo('quick', 'talk', { id: 5, phase: 'listening', to: 'looking', text: '', level: 0 }));
    act(() => engine.emitTo('quick', 'talk', { id: 5, phase: 'nothing', to: 'looking', text: '', level: 0 }));
    await settle();
    expect(engine.calls.some((c) => c.cmd === 'hide_quick')).toBe(true);
  });

  it('types settled words via execCommand and starts when Shift was held', async () => {
    const onStart = vi.fn();
    const h = await mount({ initialText: '', onStart });
    const exec = vi.fn((_cmd: string, _ui?: boolean, val?: string) => {
      h.input().value = val ?? '';
      return true;
    });
    document.execCommand = exec as unknown as typeof document.execCommand;
    act(() => engine.emitTo('quick', 'talk', { id: 9, phase: 'listening', to: 'looking', text: 'ship it', level: 0.2 }));
    act(() => engine.emitTo('quick', 'talked', { id: 9, text: 'ship it', start: true }));
    expect(exec).toHaveBeenCalledWith('insertText', false, 'ship it');
    await act(() => new Promise<void>((r) => setTimeout(r, 10)));
    expect(onStart).toHaveBeenCalledTimes(1);
  });
});
