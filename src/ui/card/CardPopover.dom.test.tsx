// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { createRoot } from 'react-dom/client';
import { act } from '../../testing/dom';
import * as fx from '../../testing/fixtures';
import { CardDetail } from './CardPopover';

/** What a worktree's popover says under its headline. */
function under(detail: string): HTMLElement {
  const lane = fx.lane({ id: '/r/northwind/app', callsign: 'app', detail });
  const el = document.createElement('div');
  const root = createRoot(el);
  act(() => root.render(<CardDetail item={{ ref: 'worktree', key: lane.id, title: lane.callsign }} data={{ ref: 'worktree', lane }} now={fx.NOW} terminal="Ghostty" todos={[]} />));
  const line = el.querySelector('.ca-cvp-excerpt')!.cloneNode(true) as HTMLElement;
  act(() => root.unmount());
  return line;
}

describe('a worktree’s popover on the Canvas', () => {
  it('has the command its session runs as code, and how long it has run', () => {
    const line = under(`{for:${fx.NOW - 12 * 60_000}} · running \`yarn test\``);
    expect(line.textContent).toBe('12m · running yarn test');
    expect(line.querySelector('code.ca-ic')?.textContent).toBe('yarn test');
  });

  it('says when its last turn was', () => {
    expect(under(`last turn {ago:${fx.NOW - 3_600_000}}`).textContent).toBe('last turn 1h ago');
  });
});
