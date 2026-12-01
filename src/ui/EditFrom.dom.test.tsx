// @vitest-environment jsdom
import { useLayoutEffect } from 'react';
import { afterEach, describe, expect, it } from 'vitest';
import { createRoot } from 'react-dom/client';
import { act } from '../testing/dom';
import * as fx from '../testing/fixtures';
import { EditDialog } from './EditFrom';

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
