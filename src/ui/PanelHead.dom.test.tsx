// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from '../testing/dom';
import type { ReactNode } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import * as fx from '../testing/fixtures';
import type { StripAction } from './Hotkey';
import { ListBar, ListTitle, ViewMenu } from './ListBar';
import type { PanelHeadOf } from './PanelHead';
import { QueueStrip, type Queue } from './SessionPanel';
import { SessionHeader } from './SessionHeader';

// jsdom has no layout, so nothing changes size.
if (typeof globalThis.ResizeObserver === 'undefined') {
  globalThis.ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
}

let root: Root | undefined;
afterEach(() => {
  act(() => root?.unmount());
  root = undefined;
  document.body.innerHTML = '';
});

function mount(node: ReactNode): HTMLElement {
  const el = document.body.appendChild(document.createElement('div'));
  root = createRoot(el);
  act(() => root!.render(node));
  return el;
}

const HEAD: PanelHeadOf = { mark: <i className="mark" />, name: <h3>Export invoices as CSV</h3>, onMenu: () => {} };
const ACTIONS: StripAction[] = [
  { label: 'Merge and done', headIcon: 'merge', inHead: 'go', chord: 'Shift+Cmd+M', title: 'Merge it, then done', run: () => {} },
  { label: 'Seen', headIcon: 'eye', chord: 'Cmd+E', title: 'Mark as seen', run: () => {} },
  { label: 'Close', inHead: 'menu', title: 'Close its terminal', run: () => {} },
  { label: 'Archive', headIcon: 'archive', title: 'It can’t be archived' },
];
const strip = (props: { actions?: StripAction[]; queue?: Queue; head?: Partial<PanelHeadOf>; notice?: { text: string; error: boolean }; say?: string; back?: { label: string; onBack: () => void } } = {}) =>
  mount(<QueueStrip hotkeys={{}} buttons={props.actions ?? ACTIONS} head={{ ...HEAD, ...props.head }} queue={props.queue} notice={props.notice} say={props.say} back={props.back} />);
const bar = (el: HTMLElement) => el.querySelector<HTMLElement>('.ca-panelhead')!;
const click = (el: Element) => (el as HTMLElement).click();
const said = (el: Element | null | undefined) => el?.textContent ?? null;

describe('the head of a panel in the main window', () => {
  it('names what the panel shows, then what’s done to it as icons that say their keys', () => {
    const el = strip();
    expect(said(bar(el).querySelector('h3'))).toBe('Export invoices as CSV');
    const icons = [...el.querySelectorAll<HTMLButtonElement>('.ca-panelhead-acts .ca-hotkey')];
    // The words stay for a screen reader and the tooltip, the key beside the icon.
    expect(icons.map((b) => [said(b.querySelector('.ca-sr')), said(b.querySelector('kbd')), b.disabled])).toEqual([
      ['Seen', '⌘E', false],
      ['Archive', null, true],
    ]);
    expect(icons.map((b) => [!!b.querySelector('svg'), b.title])).toEqual([
      [true, 'Mark as seen (⌘E)'],
      [true, 'It can’t be archived'],
    ]);
  });

  it('gives the way on its words, and leaves what’s only in the menu to ⋯', () => {
    const onMenu = vi.fn();
    const el = strip({ head: { onMenu } });
    const go = el.querySelector('.ca-hotkey.is-go');
    expect(said(go?.querySelector('span'))).toBe('Merge and done');
    expect(bar(el).textContent).not.toContain('Close');
    act(() => click(el.querySelector('.is-more')!));
    expect(onMenu).toHaveBeenCalledWith({ x: expect.any(Number), y: expect.any(Number) });
    act(() => void bar(el).dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true })));
    expect(onMenu).toHaveBeenLastCalledWith();
  });

  it('says how many wait on Next, and dims it with none', () => {
    const onNext = vi.fn();
    const el = strip({ queue: { next: { title: 'Fix the footer' }, left: 3, onNext } });
    const next = el.querySelector<HTMLButtonElement>('.is-next')!;
    expect(said(next.querySelector('b'))).toBe('3');
    expect(next.title).toContain('Fix the footer');
    // A narrow head hasn't room for its key, so the tooltip says it.
    expect(next.title).toContain(said(next.querySelector('kbd')));
    // Read out, not drawn: the tooltip has it for the pointer.
    expect(said(el.querySelector('.ca-reply-queue-note.ca-sr[role="status"]'))).toBe('3 more waiting · next: Fix the footer');
    act(() => click(next));
    expect(onNext).toHaveBeenCalledOnce();
    act(() => root!.unmount());
    expect(strip().querySelector<HTMLButtonElement>('.is-next')?.disabled).toBe(true);
  });

  it('says beside the title how the last one went, and under it what there is to know of this one', () => {
    const el = strip({ say: 'Next run in 2h', notice: { text: 'Didn’t send', error: true } });
    const next = el.querySelector('.ca-panelhead-under .ca-reply-queue-note');
    expect([said(next), next?.getAttribute('role')]).toEqual(['Next run in 2h', null]);
    const note = el.querySelector('.ca-panelhead-name > .ca-reply-queue-note');
    expect([said(note), note?.classList.contains('is-error'), note?.getAttribute('role')]).toEqual(['Didn’t send', true, 'status']);
  });

  it('drops a menu beside what its icon does, and shows no icons where none can do a thing', () => {
    const run = vi.fn();
    const el = strip({ actions: [{ label: 'Snooze', hint: '30m', headIcon: 'moon', title: 'Snooze it', run, menu: [{ label: 'For an hour', run: () => {} }], menuTitle: 'More snooze times' }] });
    const [main, more] = el.querySelectorAll<HTMLButtonElement>('.ca-hotkey-split .ca-hotkey');
    expect([said(main), more.getAttribute('aria-label')]).toEqual(['Snooze · 30m', 'More snooze times']);
    act(() => click(main));
    expect(run).toHaveBeenCalledOnce();
    expect(more.getAttribute('aria-haspopup')).toBe('menu');
    act(() => root!.unmount());
    expect(strip({ actions: [{ label: 'Seen', headIcon: 'eye', title: 'Nothing to see' }] }).querySelector('.ca-panelhead-acts')).toBeNull();
  });

  it('keeps them where they are, saying why, while the session’s device is away', () => {
    const el = mount(<QueueStrip hotkeys={{}} session={fx.session({ status: 'unread' })} head={HEAD} away={{ why: 'away', name: 'Mac mini', lastSeen: null }} />);
    const icons = [...el.querySelectorAll<HTMLButtonElement>('.ca-panelhead-acts .ca-hotkey')];
    expect(icons.map((b) => [said(b.querySelector('.ca-sr')), b.disabled])).toEqual([['Seen', true], ['Done', true], ['Snooze', true], ['Archive', true]]);
    expect(icons.every((b) => b.title.includes('Mac mini'))).toBe(true);
  });

  it('has the way back first', () => {
    const onBack = vi.fn();
    const el = strip({ back: { label: 'PR #409', onBack } });
    expect(bar(el).firstElementChild?.classList.contains('ca-panelback')).toBe(true);
    act(() => click(bar(el).firstElementChild!));
    expect(onBack).toHaveBeenCalledOnce();
  });
});

describe('a session’s header under a head that names it', () => {
  it('has no title or ⋯ of its own, and its tools at the end of its first line', () => {
    const header = (named: boolean) => <SessionHeader lane={fx.lane({ id: '/r/app' })} session={fx.session({ title: 'Export invoices' })} apps={fx.board().apps} now={fx.NOW} onOpen={() => {}} onMenu={() => {}} named={named} />;
    const el = mount(header(true));
    expect(el.querySelector('.ca-sessinsp-title')).toBeNull();
    expect(el.querySelector('[aria-label="More"]')).toBeNull();
    expect(el.querySelector('.ca-sessinsp-head')?.firstElementChild?.classList.contains('ca-sessinsp-tools')).toBe(true);
    act(() => root!.render(header(false)));
    expect(said(el.querySelector('.ca-sessinsp-title'))).toBe('Export invoices');
    expect(el.querySelector('[aria-label="More"]')).not.toBeNull();
  });
});

describe('the head of a list', () => {
  it('says what the page is and how many it lists, and nothing for none', () => {
    const el = mount(<ListBar><ListTitle count={1204}>Sessions</ListTitle></ListBar>);
    expect([said(el.querySelector('.ca-listtitle > span')), said(el.querySelector('.ca-listtitle > small'))]).toEqual(['Sessions', '1,204']);
    act(() => root!.render(<ListBar><ListTitle count={0}>Schedules</ListTitle></ListBar>));
    expect(el.querySelector('.ca-listtitle > small')).toBeNull();
  });

  it('names on View only what isn’t at its default', () => {
    const setting = (words: string | null) => ({ label: 'Group', control: null, said: words });
    const el = mount(<ViewMenu label="How PRs are listed" settings={[setting(null)]} />);
    const button = el.querySelector('.ca-viewmenu-btn')!;
    expect([button.textContent, button.getAttribute('aria-label')]).toEqual(['', 'View']);
    act(() => root!.render(<ViewMenu label="How PRs are listed" settings={[setting('by repo')]} />));
    expect([button.textContent, button.getAttribute('aria-label')]).toEqual(['by repo', 'View · by repo']);
  });
});
