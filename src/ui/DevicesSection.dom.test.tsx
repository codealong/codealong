// @vitest-environment jsdom
// What a device of yours on your tailnet that isn't linked can be asked (DevicesSection.tsx).
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import * as fx from '../testing/fixtures';
import type { Config, FoundDevice } from '../types';
import { DEVICES_OFF } from '../types';
import { DevicesPane } from './DevicesSection';

let unmount: (() => void) | null = null;
afterEach(() => {
  unmount?.();
  unmount = null;
});

/** Settings › Devices, with these devices found on the tailnet. */
async function pane(found: FoundDevice[], iroh = true) {
  engine.answer('devices', () => fx.devicesView({ enabled: true, found }));
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  unmount = () => {
    act(() => root.unmount());
    el.remove();
  };
  const cfg = { devices: { ...DEVICES_OFF, enabled: true, iroh }, accounts: [], projects: [] } as unknown as Config;
  act(() => root.render(<DevicesPane cfg={cfg} disabled={false} now={fx.NOW} onSave={async () => true} />));
  await settle();
  return el;
}

/** The card of a device found on the tailnet: its words, and the button it has. */
async function card(over: Partial<FoundDevice>, iroh = true) {
  const el = await pane([{ key: 'k', short: 'k', name: 'iMac', code: '', asking: false, older: false, ...over }], iroh);
  const named = [...el.querySelectorAll('.ca-device-name')].find((n) => n.textContent === 'iMac')!;
  const box = named.closest('.ca-ucard')!;
  return { code: box.querySelector('.ca-device-code')?.textContent ?? null, says: box.querySelector('.ca-acct-note')?.textContent ?? null, link: box.querySelector('button')?.textContent ?? null };
}

describe('the link code from another device', () => {
  it('is typed in a field like Settings’ others', async () => {
    const box = (await pane([])).querySelector('input[aria-label="Link code from another device"]')!;
    expect(box.matches('.ca-field input')).toBe(true);
  });
});

describe('a device found on your tailnet', () => {
  it('is linked from here, and shows the digits once the two have settled them', async () => {
    expect(await card({})).toEqual({ code: null, says: null, link: 'Link' });
    unmount?.();
    expect(await card({ asking: true })).toEqual({ code: null, says: 'Asking iMac…', link: null });
    unmount?.();
    expect(await card({ asking: true, code: '482 915' })).toEqual({ code: '482 915', says: 'Waiting for you to link on iMac: it shows the same code.', link: null });
  });

  it('on an older build, says what links it in place of the button', async () => {
    expect(await card({ older: true })).toEqual({ code: null, says: 'Update Codealong on iMac to link it here, or use a link code, below.', link: null });
    unmount?.();
    expect(await card({ older: true }, false)).toEqual({ code: null, says: 'Update Codealong on iMac to link it here.', link: null });
  });
});
