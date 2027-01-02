// @vitest-environment jsdom
import { engine } from '../testing/dom';
import { act, type ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useCoresBy } from '../cpu';
import type { CpuUse } from '../types';
import { CpuColumn, CpuUsers, RowCpu, SessionCpuWords } from './CpuBits';

let now = 1_790_000_000_000;
let cleanup = () => {};
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime((now += 3_600_000));
});
afterEach(() => {
  cleanup();
  cleanup = () => {};
  hide(false);
  vi.useRealTimers();
});

function hide(hidden: boolean) {
  Object.defineProperty(document, 'hidden', { configurable: true, get: () => hidden });
  document.dispatchEvent(new Event('visibilitychange'));
}

const using = (cores: Record<string, number>): CpuUse => ({
  cpus: 10,
  asOf: Date.now(),
  sessions: Object.entries(cores).map(([key, n]) => ({ key, cores: n, title: `Title ${key}`, programs: [{ name: 'rustc', cores: n * 0.75 }, { name: null, cores: n * 0.25 }] })),
  codealong: 0.5,
  apps: [],
  other: 2,
});

async function mount(children: ReactNode) {
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  act(() => root.render(children));
  await act(() => vi.advanceTimersByTimeAsync(0));
  cleanup = () => {
    act(() => root.unmount());
    host.remove();
  };
  return host;
}

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));

describe('what uses the CPU', () => {
  it('is asked for once however much shows it, every ten seconds, and not while the window is hidden', async () => {
    engine.answer('cpu_use', () => using({ a: 2.14, b: 0.3 }));
    const host = await mount(
      <>
        <RowCpu sessionKey="a" className="row" />
        <RowCpu sessionKey="b" className="row" />
        <CpuColumn sessionKey="b" />
        <CpuColumn sessionKey="idle" />
      </>,
    );
    // A row says it from half a core up; the column of a list sorted by it, whatever it is.
    expect(host.textContent).toBe('2.1 cores0.3');
    expect(engine.sent('cpu_use')).toHaveLength(1);
    engine.answer('cpu_use', () => using({ a: 0.2, b: 1 }));
    await wait(10_000);
    expect(host.textContent).toBe('1.0 cores1.0');
    hide(true);
    await wait(60_000);
    expect(engine.sent('cpu_use')).toHaveLength(2);
    await act(async () => hide(false));
    expect(engine.sent('cpu_use')).toHaveLength(3);
  });

  it('says nothing once the server can’t, rather than the last it said', async () => {
    engine.answer('cpu_use', () => using({ a: 2 }));
    const host = await mount(<RowCpu sessionKey="a" className="row" />);
    expect(host.textContent).toBe('2.0 cores');
    engine.answer('cpu_use', () => {
      throw 'No such call.';
    });
    await wait(10_000);
    expect(host.textContent).toBe('');
  });

  it('lists the sessions that use the most, shown on a click, and then the rest', async () => {
    engine.answer('cpu_use', () => using({ a: 2, b: 1 }));
    const shown = vi.fn();
    const host = await mount(<CpuUsers onShow={shown} />);
    expect(host.textContent).toBe('Using the CPUCores of 10, last minuteTitle a2.0Title b1.0Codealong0.5macOS and other apps2.0');
    const widths = [...host.querySelectorAll<HTMLElement>('.ca-meter-fill')].map((f) => f.style.width);
    expect(widths).toEqual(['100%', '50%', '25%', '100%']);
    act(() => host.querySelectorAll<HTMLButtonElement>('.ca-cpu-session')[1].click());
    expect(shown).toHaveBeenCalled();
    expect(engine.sent('show_main').at(-1)).toMatchObject({ reveal: { kind: 'session', key: 'b' } });
  });

  it('says what a session runs on a card over its figure, and nothing of one that uses next to none', async () => {
    engine.answer('cpu_use', () => using({ a: 2, b: 0.04 }));
    const host = await mount(
      <>
        <SessionCpuWords sessionKey="a" />
        <SessionCpuWords sessionKey="b" />
      </>,
    );
    expect(host.textContent).toBe('·2.0 cores');
    const words = host.querySelector('.ca-sessinsp-cpu')!;
    words.getClientRects = () => [new DOMRect(10, 10, 60, 16)] as unknown as DOMRectList;
    act(() => void words.dispatchEvent(new MouseEvent('mouseover', { bubbles: true })));
    await wait(1_000);
    expect(document.querySelector('.ca-cpucard')?.textContent).toBe('CPUCores of 10, last minuterustc1.5Short commands0.5');
  });

  it('hands a list sorted by it how much each uses to a tenth, and any other nothing', async () => {
    engine.answer('cpu_use', () => using({ a: 1.04, b: 1.01 }));
    const got: unknown[] = [];
    function List({ on }: { on: boolean }) {
      got.push(useCoresBy(on));
      return null;
    }
    await mount(
      <>
        <List on />
        <List on={false} />
      </>,
    );
    expect(got).toContainEqual(new Map([['a', 1], ['b', 1]]));
    expect(got).toContain(undefined);
  });
});
