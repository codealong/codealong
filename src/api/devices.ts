// Peer devices: discovery, linking, colors, and cross-device search (peers.rs).

import type { DeviceFound, DeviceScreen, DevicesView, LabelColor, SignInRun } from '../types';
import { appCall, serverCall, inTauri, onServerEvent } from './core';

/** Your other devices as the engine sees them now; null outside the app. */
export async function getDevices(): Promise<DevicesView | null> {
  if (!inTauri) return null;
  return serverCall('devices');
}

/** Calls `cb` with every change to your other devices: linking, connecting, and their boards. */
export function onDevices(cb: (view: DevicesView) => void): () => void {
  return onServerEvent('devices', cb);
}

/** Asks one of your devices on your tailnet to link. Resolves to the code both devices show, or
 *  null when that linked them: it still had this device. */
export async function linkDevice(key: string): Promise<string | null> {
  return serverCall('link_device', { key });
}

export async function answerLink(key: string, accept: boolean): Promise<void> {
  await serverCall('answer_link', { key, accept });
}

/** A linked device's color, for its badge everywhere; null goes back to the one its key picks. */
export async function setDeviceColor(key: string, color: LabelColor | null): Promise<void> {
  await serverCall('set_device_color', { key, color });
}

export async function unlinkDevice(key: string): Promise<void> {
  await serverCall('unlink_device', { key });
}

/** A link code for a device that isn't on your tailnet: it works once, for ten minutes. */
export async function deviceLinkCode(): Promise<string> {
  return serverCall('device_link_code');
}

/** A link code as a QR code (SVG) of the link the phone app opens, so a phone's camera links it. */
export async function linkCodeQr(code: string): Promise<string> {
  return appCall('link_code_qr', { code });
}

/** Links with the device that made this code. Resolves to its name. */
export async function linkWithCode(code: string): Promise<string> {
  return serverCall('link_with_code', { code });
}

/** What was said in sessions on your other devices, searched on each. */
export async function searchDevices(words: string[]): Promise<DeviceFound[]> {
  if (!inTauri || words.length === 0) return [];
  return serverCall('search_devices', { words });
}

/** Starts signing one of another device's accounts in, there: it answers with the provider's page
 *  to sign in on here, and a code to enter there or a box for the one it gives (signinrun.rs). */
export async function deviceSignIn(device: string, account: string): Promise<SignInRun> {
  return serverCall('device_sign_in', { device, account });
}

/** Hands a sign-in running on another device the code its page gave you. */
export async function deviceSignInCode(device: string, id: string, code: string): Promise<SignInRun> {
  return serverCall('device_sign_in_code', { device, id, code });
}

/** Where a sign-in running on another device stands. */
export async function deviceSignInState(device: string, id: string): Promise<SignInRun> {
  return serverCall('device_sign_in_state', { device, id });
}

/** Stops a sign-in running on another device. */
export async function deviceSignInCancel(device: string, id: string): Promise<void> {
  await serverCall('device_sign_in_cancel', { device, id });
}

/** Shows another of your Macs' screens in macOS's Screen Sharing: the window already open on it,
 *  else a new one (screens.rs). `name` is what to call it in what went wrong. */
export async function openScreen(name: string, screen: DeviceScreen): Promise<void> {
  if (!inTauri) return;
  await appCall('open_screen', { name, screen });
}
