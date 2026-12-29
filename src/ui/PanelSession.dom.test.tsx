// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import { act } from '../testing/dom';
import * as fx from '../testing/fixtures';
import { PanelSessions, type Place, type PlaceActs } from './PanelSession';

let unmount = () => {};
afterEach(() => unmount());

function render(node: ReactNode) {
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  act(() => root.render(node));
  unmount = () => {
    act(() => root.unmount());
    el.remove();
  };
  return el;
}

const acts = (): PlaceActs => ({ onShowLane: vi.fn(), onLaneMenu: vi.fn(), onShowSession: vi.fn(), onOpenSession: vi.fn(), onSessionMenu: vi.fn() });
const boss = fx.session({ key: 'boss', title: 'Add a guest checkout', status: 'needs', openTarget: 's|boss|focus' });
const review = fx.session({ key: 'review', title: 'Review the checkout', status: 'working', helper: { parent: 'boss' }, origin: { key: 'boss', how: 'started' } });
const done = fx.session({ key: 'done', title: 'Try a shorter form', status: 'idle' });
const away = fx.session({ key: '@ab:away', title: 'Check it on a small window', status: 'unread', openTarget: '' });
const checkout = fx.lane({ id: '/w/checkout', callsign: 'checkout', project: 'Northwind' });
const mini = fx.lane({ id: '@ab:/w/app', callsign: 'northwind-app', project: 'Northwind', device: { name: 'Mac mini', short: 'ab', color: 'purple', online: true, lastSeen: null } });
const places: Place[] = [{ lane: checkout, sessions: [done, review, boss] }, { lane: mini, sessions: [away] }];
const lines = (el: Element) => [...el.querySelectorAll('.ca-psline')];
const titles = (el: Element) => lines(el).map((l) => l.querySelector('.ca-sessinsp-kin-title')?.textContent);

describe('the sessions behind a PR, a todo or a schedule', () => {
  it('are a line each, the primary first, a helper hanging from the one it works for', () => {
    const el = render(<PanelSessions {...acts()} places={places} label="Its sessions" now={fx.NOW} home={checkout.id} primary={{ key: 'boss', means: 'Where the work goes on.' }} />);
    expect(titles(el)).toEqual(['Add a guest checkout', 'Review the checkout', 'Check it on a small window']);
    const [first, second, third] = lines(el);
    expect(first.querySelector('.ca-psline-primary')?.textContent).toBe('primary');
    expect(first.querySelector('.ca-sessinsp-elbow')).toBeNull();
    expect(second.querySelector('.ca-sessinsp-elbow')).not.toBeNull();
    expect(second.querySelector('button')?.title).toContain('Helper of “Add a guest checkout”');
    // The header's line says the worktree the first two are in; the third is on another Mac.
    expect(first.querySelector('.ca-sessinsp-lane')).toBeNull();
    expect(third.querySelector('.ca-sessinsp-lane')?.textContent).toBe('Mac mininorthwind-app');
  });

  it('say whose a teammate’s is, and nothing of where or on what it runs', () => {
    const theirs = fx.session({ key: 'team:r1:laptop:s1', account: '', title: 'Retry failed charges', status: 'idle', excerpt: 'Waiting on Sam', openTarget: '' });
    const sams = fx.lane({ id: 'team:r1:laptop:w1', path: '', callsign: 'shop', project: 'Northwind', teammate: { name: 'Sam', person: 'sam', room: 'r1', owner: 'laptop', offline: false } });
    const a = acts();
    const el = render(<PanelSessions {...a} places={[{ lane: sams, sessions: [theirs], note: 'now on main' }]} label="Its sessions" now={fx.NOW} home={checkout.id} />);
    const [line] = lines(el);
    expect(line.querySelector('.ca-devbadge.is-teammate')?.textContent).toBe('Sam');
    expect(line.querySelector('.ca-sessinsp-lane')).toBeNull();
    const main = line.querySelector<HTMLButtonElement>('.ca-sessinsp-kin')!;
    expect(main.title).toBe('Retry failed charges\nSam’s · Idle\nWaiting on Sam\nClick to show it');
    act(() => main.click());
    expect(a.onShowSession).toHaveBeenCalledWith(sams, theirs);
  });

  it('fold what’s finished under a count, a click away and back', () => {
    const el = render(<PanelSessions {...acts()} places={places} label="Its sessions" now={fx.NOW} home={checkout.id} />);
    const fold = () => el.querySelector<HTMLButtonElement>('.ca-sessinsp-kids-more')!;
    expect(fold().textContent).toBe('Show 1 finished');
    expect(fold().title).toBe('Try a shorter form');
    act(() => fold().click());
    expect(titles(el)).toContain('Try a shorter form');
    expect(fold().textContent).toBe('Hide finished');
    act(() => fold().click());
    expect(titles(el)).not.toContain('Try a shorter form');
  });

  it('do what the panel says: a click shows one, a double-click opens it, a right-click has its menu', () => {
    vi.useFakeTimers();
    try {
      const a = acts();
      const el = render(<PanelSessions {...a} places={places} label="Its sessions" now={fx.NOW} home={checkout.id} />);
      const [first, , third] = lines(el);
      const main = first.querySelector<HTMLButtonElement>('.ca-sessinsp-kin')!;
      const click = (detail: number) => act(() => void main.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, detail })));
      click(1);
      act(() => void vi.runAllTimers());
      expect(a.onShowSession).toHaveBeenCalledWith(checkout, boss);
      click(1);
      click(2);
      act(() => void main.dispatchEvent(new MouseEvent('dblclick', { bubbles: true, cancelable: true, detail: 2 })));
      act(() => void vi.runAllTimers());
      expect(a.onOpenSession).toHaveBeenCalledWith(checkout, boss);
      expect(a.onShowSession).toHaveBeenCalledTimes(1);
      const menu = (at: Element) => act(() => void at.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true })));
      menu(first);
      expect(a.onSessionMenu).toHaveBeenCalledWith(checkout, boss);
      const place = third.querySelector<HTMLButtonElement>('.ca-sessinsp-lane')!;
      act(() => place.click());
      expect(a.onShowLane).toHaveBeenCalledWith(mini);
      menu(place);
      expect(a.onLaneMenu).toHaveBeenCalledWith(mini);
      // The worktree's menu is its own, not its session's too.
      expect(a.onSessionMenu).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it('put what’s apart after the rest, once, under its words', () => {
    const before = fx.session({ key: 'before', title: 'Last month’s form', status: 'idle', earlier: true });
    const older = fx.session({ key: 'older', title: 'The form before that', status: 'idle', earlier: true });
    const el = render(<PanelSessions {...acts()} places={[{ lane: checkout, sessions: [before, boss, older] }]} label="Its sessions" now={fx.NOW} home={checkout.id} apart={{ of: (s) => !!s.earlier, says: 'Earlier work', title: '' }} />);
    // Finished, they're folded, and their words with them.
    expect(el.querySelector('.ca-pslines-apart')).toBeNull();
    act(() => el.querySelector<HTMLButtonElement>('.ca-sessinsp-kids-more')!.click());
    const list = [...el.querySelector('[role="list"]')!.children].map((c) => c.querySelector('.ca-sessinsp-kin-title')?.textContent ?? c.textContent);
    expect(list).toEqual(['Add a guest checkout', 'Earlier work', 'Last month’s form', 'The form before that']);
  });

  it('say a worktree with no session in it, but for the one the header says', () => {
    const el = render(<PanelSessions {...acts()} places={[{ lane: checkout, sessions: [] }, { lane: mini, sessions: [] }]} label="Its sessions" now={fx.NOW} home={checkout.id} />);
    expect(lines(el).map((l) => l.textContent)).toEqual(['Mac mininorthwind-app']);
    unmount();
    unmount = () => {};
    expect(render(<PanelSessions {...acts()} places={[{ lane: checkout, sessions: [] }]} label="Its sessions" now={fx.NOW} home={checkout.id} />).children).toHaveLength(0);
  });
});
