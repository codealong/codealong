// Peer devices: discovery, linking, colors, and cross-device search (peers.rs).

import type { DeviceFound, DevicesView, LabelColor } from '../types';
import { appCall, serverCall, inTauri, onServerEvent } from './core';

/** Your other devices as the engine sees them now; null outside the app. */
export async function getDevices(): Promise<DevicesView | null> {
  if (!inTauri) return null;
  return serverCall('devices');
}

/** Calls `cb` with every change to your other devices: linking, connecting, and their boards. */
export function onDevices(cb: (view: DevicesView) => void): () => void {
  return onServerEvent<DevicesView>('devices', cb);
}

/** Asks one of your devices on your tailnet to link. Resolves to the code both devices show. */
export async function linkDevice(key: string): Promise<string> {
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
  return appCall<string>('link_code_qr', { code });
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
