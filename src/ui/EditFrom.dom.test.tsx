// @vitest-environment jsdom
import { useLayoutEffect } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createRoot } from 'react-dom/client';
import { act, keyOf } from '../testing/dom';
import * as fx from '../testing/fixtures';
import { EditDialog, RewindDialog } from './EditFrom';

let cleanup: (() => void) | null = null;

afterEach(() => {
  cleanup?.();
  cleanup = null;
});

describe('EditDialog', () => {
  it('focuses its textarea at the end during commit, before passive effects run', () => {
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    cleanup = () => {
      act(() => root.unmount());
      host.remove();
    };

    const prompt = { at: Date.now(), kind: 'you' as const, text: 'Now test it\nwith the old fixtures too', failed: false, cursor: 300, n: 0 };
    let activeAtCommit: Element | null = null;
    let caretAtCommit = -1;

    function Host() {
      useLayoutEffect(() => {
        activeAtCommit = document.activeElement;
        const el = host.querySelector<HTMLTextAreaElement>('.ca-editdlg textarea');
        caretAtCommit = el ? el.selectionStart : -1;
      }, []);
      return <EditDialog session={fx.session()} prompt={prompt} onEdit={() => {}} onClose={() => {}} />;
    }

    act(() => {
      root.render(<Host />);
    });

    const box = host.querySelector<HTMLTextAreaElement>('.ca-editdlg textarea');
    expect(box).not.toBeNull();
    expect(activeAtCommit).toBe(box);
    expect(caretAtCommit).toBe(box!.value.length);
  });
});

describe('RewindDialog', () => {
  // A menu's action opens it, so React draws it and runs passive effects later: on a busy Mac, a key
  // pressed in between went to what's behind it.
  const pressedAsItShows = (chord: string) => {
    const host = document.body.appendChild(document.createElement('div'));
    const behind = document.body.appendChild(document.createElement('textarea'));
    behind.focus();
    const root = createRoot(host);
    cleanup = () => {
      act(() => root.unmount());
      host.remove();
      behind.remove();
    };
    const onClose = vi.fn();
    const onRewind = vi.fn();
    const heard = vi.fn();
    behind.addEventListener('keydown', heard);
    const questions = [{ question: 'Which size?', header: 'Size', options: [{ label: 'Small' }, { label: 'Large' }] }];
    const answered = { at: Date.now(), kind: 'result' as const, text: 'The user answered.', failed: false, cursor: 300, n: 0, answers: { 'Which size?': ['Large'] } };
    function Host() {
      useLayoutEffect(() => {
        document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...keyOf(chord) }));
      }, []);
      return <RewindDialog session={fx.session()} answered={answered} questions={questions} onRewind={onRewind} onClose={onClose} />;
    }
    act(() => root.render(<Host />));
    expect(heard).not.toHaveBeenCalled();
    return { onClose, onRewind };
  };

  it('closes at an Escape pressed as it shows', () => {
    const { onClose, onRewind } = pressedAsItShows('Esc');
    expect(onClose).toHaveBeenCalledOnce();
    expect(onRewind).not.toHaveBeenCalled();
  });

  it('forks at a ⌘⏎ pressed as it shows', () => {
    const { onRewind } = pressedAsItShows('Cmd+Enter');
    expect(onRewind).toHaveBeenCalledExactlyOnceWith(300, 'My answers to the question you just asked:\n"Which size?"="Large"');
  });
});
