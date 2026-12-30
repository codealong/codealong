// @vitest-environment jsdom
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from '../testing/dom';
import * as fx from '../testing/fixtures';
import type { DeviceView } from '../types';
import { cantBeIncognito, IncognitoChip, incognitoFor } from './IncognitoBits';

afterEach(() => {
  document.body.innerHTML = '';
});

const there = { name: 'Studio' } as DeviceView;
const picks = (incognito: boolean, appName: string | null = null) => ({ incognito, appName, setIncognito: vi.fn() });

describe('an incognito session', () => {
  it('has a chip, its icon alone on a line of a list, and any other session none', () => {
    const shown = (incognito: string | undefined, brief: boolean) => {
      const box = document.body.appendChild(document.createElement('div'));
      act(() => createRoot(box).render(<IncognitoChip session={fx.session({ incognito })} brief={brief} />));
      return box;
    };
    expect(shown('claude:atlas:root', false).textContent).toBe('Incognito');
    const brief = shown('claude:atlas:root', true);
    expect(brief.querySelector('.ca-incognitochip')?.getAttribute('title')).toMatch(/^Incognito: kept apart/);
    expect(brief.textContent).not.toMatch(/kept apart/);
    expect(shown(undefined, false).innerHTML).toBe('');
  });

  it('starts only here and where Codealong lists it, and says so rather than starting as any other', () => {
    const away = fx.lane({ device: { short: 'studio', name: 'Studio', color: 'blue', online: true } as never });
    expect(cantBeIncognito(picks(true), null, fx.lane())).toBeNull();
    for (const why of [cantBeIncognito(picks(true), there), cantBeIncognito(picks(true), null, away), cantBeIncognito(picks(true, 'Atlas Desktop'), null)]) expect(why).toMatch(/only on this machine/);
    expect(cantBeIncognito(picks(false), there, away)).toBeNull();
  });

  it('is offered where it can start, and stays to be turned off once a place that can’t is picked', () => {
    expect(incognitoFor(picks(false), null, false)).toMatchObject({ on: false });
    expect(incognitoFor(picks(false), there, false)).toBeNull();
    expect(incognitoFor(picks(false, 'Atlas Desktop'), null, false)).toBeNull();
    expect(incognitoFor(picks(true), null, true)).toBeNull();
    const on = picks(true);
    const toggle = incognitoFor(on, there, false);
    expect(toggle?.on).toBe(true);
    toggle?.onFlip();
    expect(on.setIncognito).toHaveBeenCalledWith(false);
  });
});
