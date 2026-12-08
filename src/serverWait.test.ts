import { describe, expect, it } from 'vitest';
import { noticeAction } from './notices';
import { BUSY_FRESH_NOTICE, BUSY_NOTICE, busyNotice, freshAsks, offersFresh, SLOW_AFTER_MS, slowBecause, STOP_AFTER_MS, waitWords } from './serverWait';
import type { Load, ServerWait } from './types';

const load = (over: Partial<Load>): Load => ({ level: 'calm', perCpu: 0.5, cpus: 10, memoryFree: 50, memoryShort: false, ...over });
const at = 1_000_000;

describe('waitWords', () => {
  it('says a switch carries agents and terminals over, and nothing of time while it is quick', () => {
    const w: ServerWait = { kind: 'switching', since: at, canStop: true, load: load({ memoryShort: true }) };
    expect(waitWords(w, at + 3_000)).toEqual({ what: 'Switching Codealong’s server to this build…', detail: 'Your agents and terminals carry on through it.' });
  });

  it('says how long a slow switch has taken, and why the machine may be slowing it', () => {
    const w: ServerWait = { kind: 'switching', since: at, canStop: true, load: load({ level: 'strained', memoryShort: true }) };
    expect(waitWords(w, at + 4 * 60_000 + 12_000).detail).toBe('Your agents and terminals carry on through it. 4:12 so far; it usually takes seconds. This machine is short on memory, which slows it down.');
  });

  it('gives no reason for a slow switch on a calm machine, or one whose load was not read', () => {
    const calm: ServerWait = { kind: 'switching', since: at, canStop: true, load: load({}) };
    expect(waitWords(calm, at + SLOW_AFTER_MS).detail).toBe('Your agents and terminals carry on through it. 0:15 so far; it usually takes seconds.');
    const unread: ServerWait = { kind: 'switching', since: at, canStop: true };
    expect(waitWords(unread, at + SLOW_AFTER_MS).detail).toBe('Your agents and terminals carry on through it. 0:15 so far; it usually takes seconds.');
  });

  it('says a start, and only once it is slow how long it has taken', () => {
    const w: ServerWait = { kind: 'starting', since: at, canStop: false, load: load({ level: 'busy' }) };
    expect(waitWords(w, at + 2_000)).toEqual({ what: 'Starting Codealong’s server…', detail: null });
    expect(waitWords(w, at + 20_000).detail).toBe('0:20 so far. This machine is busy, which can slow it down.');
  });

  it('says a replacement ends the server another build ran first', () => {
    const w: ServerWait = { kind: 'replacing', since: at, canStop: false };
    expect(waitWords(w, at + 1_000)).toEqual({ what: 'Replacing Codealong’s server with this build’s…', detail: 'The one another build ran is stopping first.' });
  });

  it('says a server too busy to answer runs on, and why the machine may be slowing it from the first', () => {
    const w: ServerWait = { kind: 'busy', since: at, canStop: true, load: load({ level: 'strained' }) };
    expect(waitWords(w, at + 2_000)).toEqual({
      what: 'Waiting for Codealong’s server to answer…',
      detail: 'It’s running but too busy to answer. Your agents and terminals carry on in it. This machine is strained, which slows it down.',
    });
    expect(waitWords({ ...w, load: load({}) }, at + 75_000).detail).toBe('It’s running but too busy to answer. Your agents and terminals carry on in it. 1:15 so far.');
  });
});

describe('busyNotice', () => {
  it('says a busy server in a notice where the window shows a board, with Start fresh once it has gone on a minute', () => {
    const w: ServerWait = { kind: 'busy', since: at, canStop: true, load: load({ level: 'strained' }) };
    expect(busyNotice(w, at + 30_000)).toEqual({
      key: BUSY_NOTICE,
      title: 'Codealong’s server isn’t answering',
      text: 'It’s running but too busy to answer, so what Codealong shows may be out of date. Your agents and terminals carry on in it. This machine is strained, which slows it down.',
    });
    const fresh = busyNotice(w, at + STOP_AFTER_MS);
    expect(fresh?.key).toBe(BUSY_FRESH_NOTICE);
    expect(fresh?.text).toContain(freshAsks(w));
    expect(noticeAction(fresh!)).toEqual({ label: 'End them and start fresh', startsFresh: true });
    expect(noticeAction(busyNotice(w, at + 30_000)!)).toBeNull();
    // Where it can't be ended, it's only said.
    expect(busyNotice({ ...w, canStop: false }, at + 10 * STOP_AFTER_MS)?.key).toBe(BUSY_NOTICE);
  });

  it('says nothing of the other waits, which leave no board on screen to be out of date', () => {
    expect(busyNotice({ kind: 'switching', since: at, canStop: true }, at + 10 * STOP_AFTER_MS)).toBeNull();
    expect(busyNotice({ kind: 'starting', since: at, canStop: false }, at)).toBeNull();
    expect(busyNotice(null, at)).toBeNull();
  });
});

describe('freshAsks', () => {
  it('says what a fresh start ends: the agents and terminals a switch carries over, or a busy server runs', () => {
    expect(freshAsks({ kind: 'switching', since: at, canStop: true })).toBe(
      'Start fresh ends Codealong’s server now, with the agents and terminals it’s carrying over, and starts a new one, so Codealong opens in seconds. Codealong carries their sessions on once it’s back.',
    );
    expect(freshAsks({ kind: 'busy', since: at, canStop: true })).toContain('with the agents and terminals it runs, and starts a new one');
  });
});

describe('slowBecause', () => {
  it('puts memory first, then the CPUs', () => {
    expect(slowBecause(load({ level: 'busy', memoryShort: true }))).toBe('This machine is short on memory, which slows it down.');
    expect(slowBecause(load({ level: 'strained' }))).toBe('This machine is strained, which slows it down.');
    expect(slowBecause(load({ level: 'calm' }))).toBeNull();
    expect(slowBecause(null)).toBeNull();
  });
});

describe('offersFresh', () => {
  it('offers Start fresh only on a switch that can be stopped, once it has gone on a minute', () => {
    const w: ServerWait = { kind: 'switching', since: at, canStop: true };
    expect(offersFresh(w, at + STOP_AFTER_MS - 1)).toBe(false);
    expect(offersFresh(w, at + STOP_AFTER_MS)).toBe(true);
    expect(offersFresh({ ...w, canStop: false }, at + 10 * STOP_AFTER_MS)).toBe(false);
    expect(offersFresh({ kind: 'starting', since: at, canStop: false }, at + 10 * STOP_AFTER_MS)).toBe(false);
  });

  it('offers it on a server too busy to answer the same way, where it can be ended', () => {
    const w: ServerWait = { kind: 'busy', since: at, canStop: true };
    expect(offersFresh(w, at + STOP_AFTER_MS - 1)).toBe(false);
    expect(offersFresh(w, at + STOP_AFTER_MS)).toBe(true);
    expect(offersFresh({ ...w, canStop: false }, at + 10 * STOP_AFTER_MS)).toBe(false);
  });
});
