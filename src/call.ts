// A call, from the window that makes it (ui/Call.tsx; the engine's call.rs): the microphone and
// the voice, over WebRTC straight between this page and the voice's provider. The engine passes on
// the offer and its answer, and tells the windows how the call goes (the `call` event); this holds
// what only a page can: the microphone, the connection, and the sound.

import { callAlive, callEnd, callStart } from './api';
import type { CallNow, CallPhase } from './types';

/** How often the window tells the engine it's still there (call.rs `GONE_MS` waits four times
 *  this before it hangs up). */
export const ALIVE_EVERY_MS = 5000;

/** The data channel's name, which the voice's provider goes by. */
const EVENTS = 'oai-events';

/** How long a page may take to gather the ways it can be reached before it offers those it has. */
const GATHER_MS = 2500;

/** The line a call is on, for the window to mute and hang up. */
export interface OnCall {
  id: string;
  mute: (muted: boolean) => void;
  /** Ends it, here and at the engine. */
  hangUp: () => void;
}

/** What went wrong with the microphone, in words for the person: macOS's no, or no microphone. */
export function micProblem(e: unknown): string {
  const name = e instanceof Error || e instanceof DOMException ? e.name : '';
  if (name === 'NotAllowedError') return 'macOS isn’t letting Codealong use the microphone. Turn it on in System Settings › Privacy & Security › Microphone.';
  if (name === 'NotFoundError') return 'This Mac has no microphone to use.';
  return `The microphone couldn’t be used${e instanceof Error && e.message ? `: ${e.message}` : '.'}`;
}

/** What a call's window says under the name of who you're on with. */
export function callSays(call: Pick<CallNow, 'phase' | 'waitsFor'>, muted: boolean): string {
  if (muted) return 'You’re muted';
  const says: Record<CallPhase, string> = { connecting: 'Connecting…', listening: 'Listening', working: 'Working on it', byHand: call.waitsFor ?? 'Needs you on screen' };
  return says[call.phase];
}

/** What's said once it's over: why, when it wasn't you who hung up. */
export const endedSays = (why: string | null): string => (why ? `Call ended: ${why}.` : 'Call ended.').replace(/\.\.$/, '.');

/** Resolves once the page can be seen: WebKit gives a page the microphone only then, and asks
 *  nobody meanwhile (call.rs in the app). */
function shown(): Promise<void> {
  if (document.visibilityState === 'visible') return Promise.resolve();
  return new Promise((done) => {
    const look = () => {
      if (document.visibilityState !== 'visible') return;
      document.removeEventListener('visibilitychange', look);
      done();
    };
    document.addEventListener('visibilitychange', look);
  });
}

/** Resolves once `pc` has gathered the ways it can be reached, or has had long enough to. */
function gathered(pc: RTCPeerConnection): Promise<void> {
  if (pc.iceGatheringState === 'complete') return Promise.resolve();
  return new Promise((done) => {
    const over = window.setTimeout(done, GATHER_MS);
    pc.addEventListener('icegatheringstatechange', () => {
      if (pc.iceGatheringState !== 'complete') return;
      window.clearTimeout(over);
      done();
    });
  });
}

/** Calls `who`: takes the microphone, offers it to the engine, and plays the voice that answers.
 *  `lost` is told when the connection goes, or the engine no longer has the call. Rejects with why
 *  when there's no call, everything it took let go. `over` says whether the window has given up on
 *  it meanwhile (you cancelled). */
export async function placeCall(who: string, lost: (why: string) => void, over: () => boolean): Promise<{ on: OnCall; call: CallNow }> {
  await shown();
  let mic: MediaStream;
  try {
    mic = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true } });
  } catch (e) {
    throw new Error(micProblem(e));
  }
  const pc = new RTCPeerConnection();
  const voice = new Audio();
  let beat = 0;
  let ended = false;
  const letGo = () => {
    ended = true;
    window.clearInterval(beat);
    for (const track of mic.getTracks()) track.stop();
    pc.close();
    voice.srcObject = null;
  };
  const gone = (why: string) => {
    if (ended) return;
    letGo();
    lost(why);
  };
  try {
    for (const track of mic.getAudioTracks()) pc.addTrack(track, mic);
    // The provider wants its events' channel in the offer. What comes on it the engine has too.
    pc.createDataChannel(EVENTS);
    pc.addEventListener('track', (e) => {
      voice.srcObject = e.streams[0] ?? new MediaStream([e.track]);
      void voice.play().catch(() => gone('its voice couldn’t be played'));
    });
    await pc.setLocalDescription(await pc.createOffer());
    await gathered(pc);
    if (over()) throw new Error('Cancelled.');
    const answered = await callStart(who, pc.localDescription?.sdp ?? '');
    const id = answered.call.id;
    const hangUp = () => {
      if (!ended) letGo();
      // The engine ends one whose window stops saying it's there, so a call it didn't hear is over
      // is over in moments all the same.
      void callEnd(id).catch(() => {});
    };
    if (over()) {
      hangUp();
      throw new Error('Cancelled.');
    }
    await pc.setRemoteDescription({ type: 'answer', sdp: answered.sdp });
    pc.addEventListener('connectionstatechange', () => {
      if (pc.connectionState !== 'failed') return;
      gone('the connection was lost');
      void callEnd(id).catch(() => {});
    });
    beat = window.setInterval(() => {
      callAlive(id).then(
        (on) => !on && gone('it was over'),
        // The server is away for a moment, or restarting, which ends the call and says so.
        () => {},
      );
    }, ALIVE_EVERY_MS);
    const mute = (muted: boolean) => {
      for (const track of mic.getAudioTracks()) track.enabled = !muted;
    };
    return { on: { id, mute, hangUp }, call: answered.call };
  } catch (e) {
    letGo();
    throw e;
  }
}
