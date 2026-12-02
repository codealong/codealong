// Compile-time checks proving `appCall` enforces `AppCommands` names, argument shapes, raw-byte
// payloads (`save_attachment`), and return types, and `onServerEvent('terminal-frame', ...)`
// enforces `TerminalFrame`.
import { describe, expect, it } from 'vitest';
import type { Attachment, Board, Sent, ShortcutStatus, TerminalFrame } from '../types';
import type { JsonValue } from '../wire/types';
import { appCall, onServerEvent } from './core';

function _compileTimeChecks() {
  // Valid zero-arg, all-optional-arg, JSON-arg, shared-command, and raw-byte app commands:
  const _board: Promise<Board> = appCall('get_board');
  const _qr: Promise<string> = appCall('link_code_qr', { code: 'abc' });
  const _quickDefault: Promise<ShortcutStatus> = appCall('quick_shortcut');
  const _quickChat: Promise<ShortcutStatus> = appCall('quick_shortcut', { which: 'chat' });
  const _att: Promise<Attachment> = appCall('save_attachment', new Uint8Array([1, 2]), { headers: { 'x-name': 'a.png' } });
  const _attBuf: Promise<Attachment> = appCall('save_attachment', new ArrayBuffer(4), { headers: { 'x-name': 'a.png' } });
  const _attNums: Promise<Attachment> = appCall('save_attachment', [1, 2, 3]);
  const _boardAnswerNull: Promise<void> = appCall('board_answer', { id: 1, result: null });
  const _waitingJson: Promise<JsonValue> = appCall('waiting_asked');
  const _waitingUnknown: Promise<unknown> = appCall('waiting_asked');
  const _resumed: Promise<Sent> = appCall('resume_session', { key: 'k', resume: { place: 'terminal', model: null, effort: null } });
  const _switched: Promise<Sent> = appCall('switch_session_place', { key: 'k', place: 'terminal' });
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
  // @ts-expect-error required JsonValue argument rejects undefined
  void appCall('board_answer', { id: 1, result: undefined });
  // @ts-expect-error JsonValue result cannot be narrowed to number without validation
  const _badWaiting: Promise<number> = appCall('waiting_asked');
  // @ts-expect-error incompatible return type
  const _badRet: Promise<number> = appCall('link_code_qr', { code: 'abc' });
  // @ts-expect-error incompatible terminal-frame payload
  onServerEvent('terminal-frame', (_f: { notAFrame: true }) => {});

  return [
    _board,
    _qr,
    _quickDefault,
    _quickChat,
    _att,
    _attBuf,
    _attNums,
    _boardAnswerNull,
    _waitingJson,
    _waitingUnknown,
    _resumed,
    _switched,
    _unsub,
    _badWaiting,
    _badRet,
  ];
}

describe('typed appCall and terminal-frame event', () => {
  it('compiles with expected type errors enforced by tsc', () => {
    expect(typeof _compileTimeChecks).toBe('function');
  });
});
