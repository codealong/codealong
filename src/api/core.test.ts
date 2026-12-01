// Compile-time checks proving `appCall` enforces `AppCommands` names, argument shapes, raw-byte
// payloads (`save_attachment`), and return types, and `onServerEvent('terminal-frame', ...)`
// enforces `TerminalFrame`.
import { describe, expect, it } from 'vitest';
import type { Attachment, Board, TerminalFrame } from '../types';
import { appCall, onServerEvent } from './core';

function _compileTimeChecks() {
  // Valid zero-arg, JSON-arg, and raw-byte app commands:
  const _board: Promise<Board> = appCall('get_board');
  const _qr: Promise<string> = appCall('link_code_qr', { code: 'abc' });
  const _att: Promise<Attachment> = appCall('save_attachment', new Uint8Array([1, 2]), { headers: { 'x-name': 'a.png' } });
  const _unsub = onServerEvent('terminal-frame', (_f: TerminalFrame) => {});

  // @ts-expect-error unknown app command name
  void appCall('not_an_app_command');
  // @ts-expect-error missing required argument
  void appCall('link_code_qr');
  // @ts-expect-error wrong argument field name
  void appCall('link_code_qr', { wrong: 'abc' });
  // @ts-expect-error wrong argument type
  void appCall('fit_bar', { width: '100', height: 20 });
  // @ts-expect-error unexpected args for zero-arg command
  void appCall('keep_session', { extra: true });
  // @ts-expect-error incompatible return type
  const _badRet: Promise<number> = appCall('link_code_qr', { code: 'abc' });
  // @ts-expect-error incompatible terminal-frame payload
  onServerEvent('terminal-frame', (_f: { notAFrame: true }) => {});

  return [_board, _qr, _att, _unsub, _badRet];
}

describe('typed appCall and terminal-frame event', () => {
  it('compiles with expected type errors enforced by tsc', () => {
    expect(typeof _compileTimeChecks).toBe('function');
  });
});
