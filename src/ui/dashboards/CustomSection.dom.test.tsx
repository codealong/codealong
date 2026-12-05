// @vitest-environment jsdom
import { useLayoutEffect } from 'react';
import { afterEach, describe, expect, it } from 'vitest';
import { createRoot } from 'react-dom/client';
import { act } from '../../testing/dom';
import type { DashSection } from '../../types';
import { CustomBody, type PageAsk } from './CustomSection';

let cleanup: (() => void) | null = null;

afterEach(() => {
  cleanup?.();
  cleanup = null;
});

const section: DashSection = {
  id: 'findings',
  title: 'Findings',
  width: 'auto',
  content: { kind: 'custom', html: '<p>Findings</p>', data: null },
  written: { by: { kind: 'you' }, at: 0, rev: 1 },
  history: [],
  trends: {},
};

describe('CustomBody', () => {
  // A frame starts loading its page as it's put in the page, and that page may speak at once: the
  // window listens from then, not from its passive effects a task later, when a busy machine has
  // let what the page said go by (dashboards-check.js's ask went unheard on GitHub's runner).
  it('hears its page from the moment its frame is in the page, before passive effects run', () => {
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    cleanup = () => {
      act(() => root.unmount());
      host.remove();
    };
    const asked: PageAsk[] = [];

    function Host() {
      // A parent's layout effect runs once its children's have, and before any passive effect.
      useLayoutEffect(() => {
        const frame = host.querySelector('iframe');
        window.dispatchEvent(new MessageEvent('message', { data: { codealong: 1, ask: 'open', url: 'https://example.com/a' }, source: frame?.contentWindow ?? null }));
      }, []);
      return <CustomBody dashboard="security" s={section} html="<p>Findings</p>" data={null} now={0} onAsk={(a) => asked.push(a)} />;
    }

    act(() => {
      root.render(<Host />);
    });

    expect(asked).toEqual([{ ask: 'open', url: 'https://example.com/a' }]);
  });
});
