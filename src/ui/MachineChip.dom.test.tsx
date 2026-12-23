// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, engine } from '../testing/dom';
import { createRoot } from 'react-dom/client';
import { platform, setPlatform } from '../platform';
import * as fx from '../testing/fixtures';
import type { DeviceView } from '../types';
import { MachineChip } from './MachineChip';

const SCREEN = { host: 'sams-mac-mini.tail1234.ts.net', addresses: ['100.101.1.2'] };
const mini = (over: Partial<DeviceView> = {}) => fx.deviceView({ name: 'Sam’s Mac mini', online: true, via: 'tailscale', screen: SCREEN, ...over });
const was = platform();
const realResizeObserver = globalThis.ResizeObserver;
let cleanup: (() => void) | null = null;

beforeEach(() => {
  setPlatform('mac');
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
});

afterEach(() => {
  cleanup?.();
  cleanup = null;
  setPlatform(was);
  globalThis.ResizeObserver = realResizeObserver;
});

function mount(device: DeviceView, short = false): HTMLButtonElement {
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  cleanup = () => {
    act(() => root.unmount());
    host.remove();
  };
  act(() => root.render(<MachineChip device={device} now={fx.NOW} short={short} />));
  const chip = host.querySelector<HTMLButtonElement>('.ca-devbadge')!;
  // jsdom lays nothing out, and the card closes beside what isn't on the page.
  chip.getClientRects = () => [new DOMRect(600, 20, 120, 22)] as unknown as DOMRectList;
  return chip;
}

const card = () => document.querySelector('.ca-machinecard');
const screenButton = () => card()?.querySelector<HTMLButtonElement>('.ca-machinecard-screen') ?? null;
const click = (el: HTMLElement) => act(async () => el.click());

describe('the machine a session is on', () => {
  it('takes the focus when opened from the keyboard, but not when the pointer rests on it after', { timeout: 60_000 }, async () => {
    const chip = mount(mini());
    // A key's click counts no presses (`detail` 0), as `click()` does.
    await click(chip);
    expect(document.activeElement).toBe(screenButton());
    await act(async () => void document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })));
    expect(card()).toBeNull();

    const field = document.body.appendChild(document.createElement('textarea'));
    try {
      field.focus();
      await act(async () => void chip.dispatchEvent(new MouseEvent('mouseover', { bubbles: true })));
      // At once while the last one has just closed, or after the pointer's moment of rest.
      await vi.waitFor(
        async () => {
          await act(async () => {});
          expect(card()).not.toBeNull();
        },
        { timeout: 30_000 },
      );
      expect(document.activeElement).toBe(field);
    } finally {
      field.remove();
    }
  });

  it('names it whole, and a click shows its card at once and puts it away', async () => {
    const chip = mount(mini());
    expect(chip.textContent).toBe('Sam’s Mac mini');
    expect(card()).toBeNull();
    await click(chip);
    expect(card()?.textContent).toContain('Connected on your tailnet');
    await click(chip);
    expect(card()).toBeNull();
  });

  it('says it’s away, and that it connects by itself, with a shorter name in a card, where its title needs the room', async () => {
    const gone = mini({ online: false, via: null, screen: undefined, lastSeen: fx.NOW - 2 * 60_000 });
    const chip = mount(gone);
    expect([chip.className.includes('is-away'), chip.querySelector('.ca-devbadge-away')?.textContent]).toEqual([true, 'away']);
    expect(chip.getAttribute('aria-label')).toContain('away');
    await click(chip);
    expect(card()?.textContent).toContain('Codealong keeps looking for it, and connects by itself.');
    cleanup!();
    const small = mount(gone, true);
    expect(small.className).toContain('is-away');
    expect(small.querySelector('.ca-devbadge-away')?.textContent).toBe('away');
    expect(small.textContent!.length).toBeLessThan(chip.textContent!.length);
    cleanup!();
    // One that's there and forgot this one is connected: solid, and not away.
    expect(mount(mini({ linkedBack: false })).className).not.toContain('is-away');
  });

  it('opens its screen where the engine says it is, and goes', async () => {
    await click(mount(mini()));
    await click(screenButton()!);
    expect(engine.sent('open_screen')).toEqual([{ name: 'Sam’s Mac mini', screen: SCREEN }]);
    expect(card()).toBeNull();
  });

  it('says on the card what kept it from opening, which can be asked again', async () => {
    engine.answer('open_screen', () => {
      throw 'Sam’s Mac mini isn’t sharing its screen.';
    });
    await click(mount(mini()));
    await click(screenButton()!);
    expect(card()?.querySelector('[role=alert]')?.textContent).toBe('Sam’s Mac mini isn’t sharing its screen.');
    expect(screenButton()?.disabled).toBe(false);
  });

  it('has no button where it can’t, and says why of one that’s connected', async () => {
    await click(mount(mini({ screen: undefined, via: 'iroh' })));
    expect(screenButton()).toBeNull();
    expect(card()?.textContent).toMatch(/for a Mac on your tailnet/);
  });

  it('says nothing of Screen Sharing where there is none', async () => {
    setPlatform('linux');
    await click(mount(mini()));
    expect(screenButton()).toBeNull();
    expect(card()?.textContent).not.toMatch(/screen/i);
  });
});
