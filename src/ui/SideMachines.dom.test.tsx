// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { act } from '../testing/dom';
import { createRoot } from 'react-dom/client';
import * as fx from '../testing/fixtures';
import type { DevicesView } from '../types';
import { SideMachines } from './SideMachines';

const realResizeObserver = globalThis.ResizeObserver;
let cleanup: (() => void) | null = null;

beforeEach(() => {
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
});

afterEach(() => {
  cleanup?.();
  cleanup = null;
  globalThis.ResizeObserver = realResizeObserver;
});

const linked = (over: Partial<DevicesView> = {}) =>
  fx.devicesView({
    devices: [
      fx.deviceView({ key: 'mini', short: 'mini', name: 'Sam’s Mac mini', color: 'teal', online: true, via: 'tailscale' }),
      fx.deviceView({ key: 'studio', short: 'studio', name: 'Studio', color: 'purple', online: false, lastSeen: fx.NOW - 2 * 3_600_000 }),
    ],
    phones: [fx.deviceView({ key: 'phone', short: 'phone', name: 'Sam’s iPhone', kind: 'phone', online: true })],
    ...over,
  });

function mount(devices: DevicesView | null, rail = false): HTMLElement {
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  cleanup = () => {
    act(() => root.unmount());
    host.remove();
  };
  act(() => root.render(<SideMachines devices={devices} now={fx.NOW} rail={rail} />));
  return host;
}

const rows = (host: HTMLElement) => [...host.querySelectorAll<HTMLButtonElement>('.ca-sidemachine')];
const said = (host: HTMLElement) => rows(host).map((r) => r.getAttribute('aria-label'));
const lit = (host: HTMLElement) => rows(host).map((r) => r.querySelectorAll('.ca-sidemachine-dot.is-online').length === 1);
const card = () => document.querySelector('.ca-machinecard');

describe('your machines in the sidebar', () => {
  it('lists this one, then the linked ones, each with whether it’s online, and no phones', () => {
    const host = mount(linked());
    expect(said(host)).toEqual(['MacBook Pro, this machine, online', 'Sam’s Mac mini, online', 'Studio, offline']);
    expect(lit(host)).toEqual([true, true, false]);
    // Without its owner's name in front, as its badge has it, and one that's offline in words too.
    expect(rows(host).map((r) => r.textContent)).toEqual(['MacBook ProThis machine', 'Mac mini', 'StudioOffline']);
  });

  it('shows the others alone on the rail', () => {
    const host = mount(linked(), true);
    expect(said(host)).toEqual(['Sam’s Mac mini, online', 'Studio, offline']);
    expect(lit(host)).toEqual([true, false]);
    expect(host.textContent).toBe('');
  });

  it('shows nothing with none linked, with devices off, or before they’re read', () => {
    for (const none of [linked({ devices: [] }), linked({ enabled: false }), null]) {
      for (const rail of [false, true]) {
        expect(mount(none, rail).childElementCount).toBe(0);
        cleanup?.();
        cleanup = null;
      }
    }
  });

  it('says on a click when one that’s offline was last seen, and another click puts that away', async () => {
    const studio = rows(mount(linked()))[2];
    // jsdom lays nothing out, and the card closes beside what isn't on the page.
    studio.getClientRects = () => [new DOMRect(8, 400, 200, 28)] as unknown as DOMRectList;
    await act(async () => studio.click());
    expect(card()?.textContent).toContain('Last seen 2h ago');
    await act(async () => studio.click());
    expect(card()).toBeNull();
  });
});
