// @vitest-environment jsdom
// What a page does on a call (call.ts): the microphone taken once the page shows, the offer made
// and answered, muting, and everything let go however it ends, against stand-ins for the browser's
// microphone and WebRTC, and the engine's (testing/tauri.ts).
// @ts-expect-error no @types/node
import { readFileSync } from 'node:fs';
// @ts-expect-error no @types/node
import { fileURLToPath } from 'node:url';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { engine } from './testing/dom';
import { ALIVE_EVERY_MS, callSays, endedSays, micProblem, placeCall } from './call';
import { saidOnCall } from './listening';

class Track {
  enabled = true;
  stopped = false;
  stop() {
    this.stopped = true;
  }
}
let track: Track;
let pcs: Peer[];

class Peer extends EventTarget {
  iceGatheringState = 'complete';
  connectionState = 'new';
  localDescription: { sdp: string } | null = null;
  remote: unknown = null;
  channels: string[] = [];
  tracks: unknown[] = [];
  closed = false;
  constructor() {
    super();
    pcs.push(this);
  }
  addTrack(t: unknown) {
    this.tracks.push(t);
  }
  createDataChannel(name: string) {
    this.channels.push(name);
  }
  async createOffer() {
    return { type: 'offer', sdp: 'offer' };
  }
  async setLocalDescription(d: { sdp: string }) {
    this.localDescription = d;
  }
  async setRemoteDescription(d: unknown) {
    this.remote = d;
  }
  close() {
    this.closed = true;
  }
  goes(state: string) {
    this.connectionState = state;
    this.dispatchEvent(new Event('connectionstatechange'));
  }
}

let getUserMedia: ReturnType<typeof vi.fn>;
let visible: DocumentVisibilityState;
const call = { id: 'c1', with: 'claude:a:1', name: 'Kestrel', phase: 'connecting', lines: [], ended: false };

beforeEach(() => {
  track = new Track();
  pcs = [];
  visible = 'visible';
  getUserMedia = vi.fn(async () => ({ getTracks: () => [track], getAudioTracks: () => [track] }));
  vi.stubGlobal('RTCPeerConnection', Peer);
  Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: { getUserMedia } });
  Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => visible });
  engine.answer('call_start', () => ({ sdp: 'answer', call }));
  engine.answer('call_alive', () => true);
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

const never = () => false;
const sent = engine.sent;

describe('a call', () => {
  it('offers the microphone to the engine and takes its voice’s answer', async () => {
    const { on, call: now } = await placeCall('claude:a:1', () => {}, never);
    expect(sent('call_start')).toEqual([{ with: 'claude:a:1', offer: 'offer' }]);
    expect(pcs[0]).toMatchObject({ remote: { type: 'answer', sdp: 'answer' }, channels: ['oai-events'], tracks: [track] });
    expect([on.id, now.name]).toEqual(['c1', 'Kestrel']);
    on.mute(true);
    expect(track.enabled).toBe(false);
    on.mute(false);
    expect(track.enabled).toBe(true);
    on.hangUp();
    expect([track.stopped, pcs[0].closed, sent('call_end')]).toEqual([true, true, [{ id: 'c1' }]]);
  });

  it('waits for its page to show before it asks for the microphone, which WebKit never answers before', async () => {
    visible = 'hidden';
    const placed = placeCall('claude:a:1', () => {}, never);
    await Promise.resolve();
    expect(getUserMedia).not.toHaveBeenCalled();
    visible = 'visible';
    document.dispatchEvent(new Event('visibilitychange'));
    (await placed).on.hangUp();
    expect(getUserMedia).toHaveBeenCalledOnce();
  });

  it('lets the microphone go when the engine turns it down', async () => {
    engine.answer('call_start', () => {
      throw 'You’re on a call with Atlas already.';
    });
    await expect(placeCall('claude:a:1', () => {}, never)).rejects.toBe('You’re on a call with Atlas already.');
    expect([track.stopped, pcs[0].closed]).toEqual([true, true]);
  });

  it('says macOS isn’t allowing the microphone, and asks the engine for nothing', async () => {
    getUserMedia.mockRejectedValue(new DOMException('no', 'NotAllowedError'));
    await expect(placeCall('claude:a:1', () => {}, never)).rejects.toThrow('Privacy & Security › Microphone');
    expect(sent('call_start')).toEqual([]);
  });

  it('hangs up one you gave up on while its voice was answering', async () => {
    let over = false;
    engine.answer('call_start', () => {
      over = true;
      return { sdp: 'answer', call };
    });
    await expect(placeCall('claude:a:1', () => {}, () => over)).rejects.toThrow('Cancelled');
    expect([track.stopped, sent('call_end')]).toEqual([true, [{ id: 'c1' }]]);
  });

  it('ends once when the connection is lost, and when the engine no longer has it', async () => {
    const lost = vi.fn();
    await placeCall('claude:a:1', lost, never);
    pcs[0].goes('disconnected');
    expect(lost).not.toHaveBeenCalled();
    pcs[0].goes('failed');
    pcs[0].goes('failed');
    expect(lost.mock.calls).toEqual([['the connection was lost']]);
    expect(track.stopped).toBe(true);

    vi.useFakeTimers();
    const gone = vi.fn();
    const placed = placeCall('claude:a:1', gone, never);
    await vi.advanceTimersByTimeAsync(0);
    await placed;
    await vi.advanceTimersByTimeAsync(ALIVE_EVERY_MS);
    expect(gone).not.toHaveBeenCalled();
    engine.answer('call_alive', () => false);
    await vi.advanceTimersByTimeAsync(ALIVE_EVERY_MS);
    expect(gone.mock.calls).toEqual([['it was over']]);
  });
});

describe('what a call says', () => {
  it('names what it waits on, and that you’re muted over anything', () => {
    expect(callSays({ phase: 'working', waitsFor: null }, false)).toBe('Working on it');
    expect(callSays({ phase: 'byHand', waitsFor: 'It needs your approval: npm publish' }, false)).toBe('It needs your approval: npm publish');
    expect(callSays({ phase: 'listening', waitsFor: null }, true)).toBe('You’re muted');
  });

  it('says why it ended only when it wasn’t you', () => {
    expect(endedSays(null)).toBe('Call ended.');
    expect(endedSays('voice was turned off')).toBe('Call ended: voice was turned off.');
    expect(endedSays('usage limit reached.')).toBe('Call ended: usage limit reached.');
    expect(micProblem(new DOMException('x', 'NotFoundError'))).toContain('no microphone');
  });
});

describe('what the page and the app hold alike', () => {
  const read = (path: string) => readFileSync(fileURLToPath(new URL(path, import.meta.url)), 'utf8');

  it('the window is the card’s size, with the same room for its shadow on every side', () => {
    const [w, h] = /const SIZE: \(f64, f64\) = \((\d+)\.0, (\d+)\.0\);/.exec(read('../src-tauri/src/call.rs'))!.slice(1).map(Number);
    const card = /\n\.ca-call \{([^}]*)\}/.exec(read('./ui/Call.css'))![1];
    for (const rule of ['top: 12px;', 'left: 12px;', `width: ${w - 24}px;`, `height: ${h - 24}px;`]) expect(card).toContain(rule);
  });

  it('what a session is told of a call begins as the conversation looks for it', () => {
    const said = /pub const SAID: &str = "([^"]*)";/.exec(read('../src-tauri/crates/engine/src/call.rs'))![1];
    const resumed = /pub const RESUMED_TO_TELL: &str = "([^"]*)";/.exec(read('../src-tauri/crates/core/src/marks.rs'))![1];
    expect(saidOnCall(`${said}\n\nRun the tests\n\nYour reply is read out to them.`)).toBe('Run the tests');
    expect(saidOnCall(`${resumed}\n\n${said}\n\nRun the tests\n\nYour reply is read out to them.`)).toBe('Run the tests');
  });
});
