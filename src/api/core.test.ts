// Compile-time checks proving `appCall` enforces `AppCommands` names, argument shapes, raw-byte
// payloads (`save_attachment`), and return types, `onServerEvent('terminal-frame', ...)`
// enforces `TerminalFrame`, `FieldOk`/`SameShape`/`SameNames` catch structural mismatches,
// and generated wire types accept serde-omitted optional fields.
import { describe, expect, it } from 'vitest';
import type { FieldOk, Holds, Names, SameNames, SameShape } from '../testing/wireCompat';
import type { Attachment, Board, ExperimentPresetCfg, Listening, PrDetail, PrItem, ScheduleFired, Sent, ShortcutStatus, TerminalFrame } from '../types';
import type { JsonValue } from '../wire/types';
import { appCall, onServerEvent } from './core';

type _FieldOkChecks = [
  Holds<SameNames<'id' | 'more', Names<{ id: string } | { id: string; more: string }>>>,
  Holds<SameNames<'0', Names<{ 0: string }>>>,
  // @ts-expect-error: `more` is only in the target type.
  Holds<SameNames<'id', Names<{ id: string; more?: string }>>>,
  Holds<SameShape<{ a: number; b: string | null; c?: string | null; d: string }, { a: number; b: string | null; c?: string | null; d: 'x' | 'y' }>>,
  // @ts-expect-error: optional nullable wire field must still require `null` in target.
  Holds<SameShape<{ c?: string | null }, { c?: string }>>,
  // @ts-expect-error: `PrItem['requestedBy']` can serialize as `null`, so `string | undefined` alone is unsafe.
  Holds<FieldOk<PrItem['requestedBy'], string | undefined>>,
  Holds<FieldOk<PrItem['requestedBy'], string | null | undefined>>,
  // @ts-expect-error: wire `a` is number, target is string.
  Holds<SameShape<{ a: number }, { a: string }>>,
  // @ts-expect-error: wire `a` is nullable, target isn't.
  Holds<SameShape<{ a: string | null }, { a: string }>>,
  // @ts-expect-error: wire `a` is optional, target is required.
  Holds<SameShape<{ a?: string }, { a: string }>>,
  // @ts-expect-error: wire closed enum has 'b' which target union lacks.
  Holds<SameShape<{ a: 'a' | 'b' }, { a: 'a' }>>,
  // @ts-expect-error: target's required `b` is missing from wire.
  Holds<FieldOk<{ a: number }, { a: number; b: string }>>,
  // Nested object field types, nullability, and optionality on `FieldOk`:
  Holds<FieldOk<{ nested: { count: number; label?: string | null } }, { nested: { count: number; label?: string | null } }>>,
  // @ts-expect-error: nested field type mismatch.
  Holds<FieldOk<{ nested: { count: number } }, { nested: { count: string } }>>,
  // @ts-expect-error: nested field nullable in wire, non-null in target.
  Holds<FieldOk<{ nested: { label: string | null } }, { nested: { label: string } }>>,
  // @ts-expect-error: nested field optional in wire, required in target.
  Holds<FieldOk<{ nested: { label?: string } }, { nested: { label: string } }>>,
];

function _compileTimeChecks() {
  // Valid zero-arg, all-optional-arg, JSON-arg, shared-command, and raw-byte app commands:
  const _board: Promise<Board> = appCall('get_board');
  const _qr: Promise<string> = appCall('link_code_qr', { code: 'abc' });
  const _quickDefault: Promise<ShortcutStatus> = appCall('quick_shortcut');
  const _quickChat: Promise<ShortcutStatus> = appCall('quick_shortcut', { which: 'chat' });
  const _att: Promise<Attachment> = appCall('save_attachment', new Uint8Array([1, 2]), { headers: { 'x-name': 'a.png' } });
  const _attBuf: Promise<Attachment> = appCall('save_attachment', new ArrayBuffer(4), { headers: { 'x-name': 'a.png' } });
  const _boardAnswerNull: Promise<void> = appCall('board_answer', { id: 1, result: null });
  const _waitingJson: Promise<JsonValue> = appCall('waiting_asked');
  const _waitingUnknown: Promise<unknown> = appCall('waiting_asked');
  const _resumed: Promise<Sent> = appCall('resume_session', { key: 'k', resume: { place: 'terminal', model: null, effort: null } });
  const _switched: Promise<Sent> = appCall('switch_session_place', { key: 'k', place: 'terminal' });
  const _unsub = onServerEvent('terminal-frame', (_f: TerminalFrame) => {});

  // Wire types accept serde-omitted forms (`skip_serializing_if`) and nullable/absent fields:
  const _listeningNoStart: Listening = { id: 'l1', session: 's1', sources: [{ name: 'Mic', kind: 'mic' }], role: 'notes', prompt: '', locale: 'en-US', startedAt: 1, lines: 0, told: 0, toldAt: 0, heardAt: 0, failures: 0, done: false };
  const _firedNoFresh: ScheduleFired = { id: 'f1', schedule: 'sc1', at: 1, key: 'k1', title: 't', text: 'go', byHand: false };
  const _presetNoJudges: ExperimentPresetCfg = { arms: ['claude', 'codex'] };
  const _prReqNull: Pick<PrItem, 'requestedBy'> = { requestedBy: null };
  const _prReqOmitted: Pick<PrItem, 'requestedBy'> = {};
  const _prDetailNoComments: PrDetail = { bodyHtml: '', mergeable: null, commits: 1, reviews: [], requested: [], files: [], moreFiles: false };
  // @ts-expect-error: ExperimentPresetCfg.judges may be omitted on the wire, so `.length` without narrowing must fail.
  const _presetJudgesLen: number = _presetNoJudges.judges.length;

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
  // @ts-expect-error number[] is coerced to a CSV string by Tauri's fetch body, not raw bytes
  void appCall('save_attachment', [1, 2, 3]);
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
    _boardAnswerNull,
    _waitingJson,
    _waitingUnknown,
    _resumed,
    _switched,
    _unsub,
    _listeningNoStart,
    _firedNoFresh,
    _presetNoJudges,
    _prReqNull,
    _prReqOmitted,
    _prDetailNoComments,
    _presetJudgesLen,
    _badWaiting,
    _badRet,
  ] as unknown as _FieldOkChecks;
}

describe('typed appCall and terminal-frame event', () => {
  it('compiles with expected type errors enforced by tsc', () => {
    expect(typeof _compileTimeChecks).toBe('function');
  });
});
