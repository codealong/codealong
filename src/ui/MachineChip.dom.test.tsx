// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, engine } from '../testing/dom';
import { createRoot } from 'react-dom/client';
import { platform, setPlatform } from '../platform';
import * as fx from '../testing/fixtures';
import type { DeviceView, Load, Pulse, PulseCard } from '../types';
import { DeviceBadge } from './DeviceBadge';
import { MachineChip, MachinesShown } from './MachineChip';

const SCREEN = { host: 'sams-mac-mini.tail1234.ts.net', addresses: ['100.101.1.2'] };
const mini = (over: Partial<DeviceView> = {}) => fx.deviceView({ name: 'Sam’s Mac mini', online: true, via: 'tailscale', screen: SCREEN, ...over });
const LOAD: Load = { level: 'busy', perCpu: 1.2, cpus: 10, memoryFree: 75, memoryShort: false };
/** A call the line still shows, on the page's own clock. */
const BEATS: Pulse = { beats: [{ at: Date.now() - 9_000, account: 'claude', output: 400 }], perMinute: 7, perSecond: 52, lastAt: fx.NOW - 9_000, asOf: fx.NOW, network: { received: 4_240_000, sent: 310_000 } };
const SPAN = { calls: 912, sessions: 6, output: 500_000, prompt: 0, cacheRead: 0, api: 0, unpriced: 0 };
const HOUR: PulseCard = { hour: SPAN, day: SPAN, peakPerSecond: 0, busiest: null, models: [{ key: 'gpt-6.3', output: 500_000, accounts: [{ key: 'claude', output: 500_000 }] }], rest: [], plans: [] };
const was = platform();
const realResizeObserver = globalThis.ResizeObserver;
let cleanup: (() => void) | null = null;
/** The mounted chip's machine, as the next push has it. */
let again: (device: DeviceView) => void = () => {};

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
  again = (next) => act(() => root.render(<MachineChip device={next} now={fx.NOW} short={short} />));
  again(device);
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

  it('has the machine’s own heartbeat and readings on its card, asked of it only while that’s up', async () => {
    engine.answer('device_pulse', BEATS);
    engine.answer('device_pulse_card', HOUR);
    const chip = mount(mini({ load: LOAD, usage: [fx.usage({ account: 'claude' })] }));
    expect(engine.sent('device_pulse')).toEqual([]);
    await click(chip);
    expect(engine.sent('device_pulse')).toEqual([{ device: 'a1b2c3d4e5' }]);
    expect(engine.sent('device_pulse_card')).toEqual([{ device: 'a1b2c3d4e5' }]);
    // Never this machine's under its name.
    expect(engine.sent('pulse')).toEqual([]);
    const line = card()?.querySelector('.ca-hovercard-head .ca-pulse');
    expect(line?.classList.contains('is-busy')).toBe(true);
    const beats = line?.querySelectorAll<SVGStopElement>('.ca-pulse-beat') ?? [];
    expect(beats).toHaveLength(1);
    // The same account wrote the model, so its bar is the beat's color: the machine's first account's.
    expect(beats[0].style.stopColor).toBe('var(--chart-1)');
    expect(card()?.querySelector<HTMLElement>('.ca-pulse-models .ca-meter-fill i')?.style.background).toBe('var(--chart-1)');
    for (const said of ['Busy', '75% free', 'Network4.2 MB/s down310 KB/s up', '7 calls/min', '52 tokens/s', '912 calls · 6 sessions · 500K tokens written', 'gpt-6.3']) expect(card()?.textContent).toContain(said);
  });

  it('says to update a machine from before it could answer, with the readings its feed has', async () => {
    const why = 'Update Codealong on Mac mini to see its model calls here.';
    engine.answer('device_pulse', () => { throw why; });
    engine.answer('device_pulse_card', () => { throw why; });
    await click(mount(mini({ load: LOAD })));
    expect(card()?.textContent).toContain(why);
    expect(card()?.textContent).toContain('75% free');
    expect(card()?.querySelector('.ca-pulse, .ca-hovercard-error')).toBeNull();
  });

  it('puts the heartbeat away with the rest when the machine drops off while its card is up', async () => {
    engine.answer('device_pulse', BEATS);
    engine.answer('device_pulse_card', HOUR);
    await click(mount(mini({ load: LOAD })));
    expect(card()?.querySelector('.ca-pulse')).not.toBeNull();
    again(mini({ online: false, via: null, screen: undefined, lastSeen: fx.NOW, load: null }));
    expect(card()?.textContent).toContain('Codealong keeps looking for it');
    expect(card()?.querySelector('.ca-pulse, .ca-pulse-model, .ca-pulse-load')).toBeNull();
  });

  it('asks nothing of a machine that’s away', async () => {
    await click(mount(mini({ online: false, via: null, screen: undefined, load: LOAD })));
    expect(engine.sent('device_pulse')).toEqual([]);
    expect(card()?.querySelector('.ca-pulse-model, .ca-pulse-load')).toBeNull();
  });
});

describe('the machine a row is on', () => {
  async function rest(inWindow: boolean, plain = false): Promise<HTMLElement> {
    const device = mini({ load: LOAD });
    const badge = <DeviceBadge device={device} now={fx.NOW} plain={plain} />;
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    cleanup = () => {
      act(() => root.unmount());
      host.remove();
    };
    act(() => root.render(inWindow ? <MachinesShown devices={fx.devicesView({ devices: [device] })} usage={[]}>{badge}</MachinesShown> : badge));
    const chip = host.querySelector<HTMLElement>('.ca-devbadge')!;
    chip.getClientRects = () => [new DOMRect(600, 20, 90, 16)] as unknown as DOMRectList;
    vi.useFakeTimers();
    try {
      await act(async () => {
        chip.dispatchEvent(new MouseEvent('mouseover', { bubbles: true, relatedTarget: document.body }));
        await vi.advanceTimersByTimeAsync(400);
      });
    } finally {
      vi.useRealTimers();
    }
    return chip;
  }

  it('shows the machine’s card as the pointer rests on its chip, in place of a tooltip', async () => {
    engine.answer('device_pulse', BEATS);
    engine.answer('device_pulse_card', HOUR);
    const chip = await rest(true);
    expect(chip.title).toBe('');
    expect(card()?.textContent).toContain('Sam’s Mac mini');
    expect(card()?.textContent).toContain('7 calls/min');
    expect(screenButton()).not.toBeNull();
  });

  it('keeps its tooltip where there’s no room for the card, or a dialog would cover it', async () => {
    expect((await rest(false)).title).toBe('On Sam’s Mac mini');
    expect(card()).toBeNull();
    cleanup!();
    expect((await rest(true, true)).title).toBe('On Sam’s Mac mini');
    expect(card()).toBeNull();
  });
});
