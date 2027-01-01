// The mode a session runs in (`Session.mode`), as its harness names it: Claude Code's Manual,
// Plan or Bypass, Codex's Approve for me or Full Access, OpenCode's agent, Cursor's auto-run.
// It's said in the reply box's foot beside where it runs, in the same case ("Bypass",
// "Background"; a lowercase mode beside them read as a mistake, 2026-11-13) (SessionReply.tsx),
// and in the header's Details for a session with no box; what the mode means is its tooltip.
// Where the session offers its modes here (`Session.modes`) it's switched here (`ModeMenu`): one
// Codealong runs through its agent, one in a terminal or a background job by Shift+Tab pressed
// there, or a pick in Codex's `/permissions` (cycle.rs). The chip opens them
// above the box, as Shift+Tab in the box
// steps to the next, as it does in Claude Code's terminal. Any other has its mode changed where
// it runs, so Codealong only says it. A mode Codealong expects after a press, which the harness
// writes only with the next prompt (`SessionMode.expected`), is said in italics.

import { useEffect, useState } from 'react';
import { setSessionAcceptAll } from '../api';
import type { ModeKind, Session, SessionMode } from '../types';
import { BoxMenu } from './ModelMenu';
import { cx, Icon } from './primitives';
import { bare, keysIn } from '../platform';

/** An icon for how much it does without asking. */
export const MODE_ICON: Record<ModeKind, string> = {
  plan: 'map',
  'read-only': 'eye',
  asks: 'user-check',
  edits: 'pencil',
  auto: 'robot',
  skips: 'bolt',
  other: 'shield',
};

const iconOf = (mode: SessionMode) => MODE_ICON[mode.kind] ?? MODE_ICON.other;

/** What the chip's tooltip says of the mode it's in. */
function modeSaid(mode: SessionMode) {
  const expected = mode.expected ? `, as Codealong expects after pressing ⇧⇥ in its terminal: it says which mode it's in only with your next message` : '';
  return keysIn(`Its mode: ${mode.label}${expected}. ${mode.detail}`);
}

export function ModeLabel({ mode, small = false }: { mode: SessionMode; small?: boolean }) {
  return (
    <span className={cx('ca-mode', small && 'is-small', mode.expected && 'is-expected')} title={modeSaid(mode)}>
      <Icon name={iconOf(mode)} size={small ? 11 : 12} />
      <span className="ca-mode-name">{mode.label}</span>
    </span>
  );
}

/** The mode after the one it's in, in its agent's order and round again, as Shift+Tab steps
 *  through Claude Code's; the first when it's in none of them. */
export function nextMode(modes: SessionMode[], mode: SessionMode | undefined): SessionMode | null {
  const switchable = modes.filter((m) => m.id);
  if (switchable.length === 0) return null;
  const at = switchable.findIndex((m) => m.id === mode?.id);
  return switchable[(at + 1) % switchable.length];
}

/** Codealong's per-session Accept all override passed into `ModeMenu` for hosted sessions. */
export interface ModeAcceptAll {
  on: boolean;
  onToggle: () => void;
}

const ACCEPT_ALL_ON_TITLE = 'Codealong is automatically allowing tool-call permission prompts for this session (plans, questions and links still ask). Click to turn off.';
const ACCEPT_ALL_OFF_TITLE = 'Dangerously accept all: have Codealong automatically allow tool-call permission prompts for this session (plans, questions and links still ask).';

/** Accept all switch rendered in `ModeMenu`'s foot for hosted sessions. Uses `aria-disabled`
 *  rather than HTML `disabled` while a toggle is in flight so keyboard focus isn't dropped. */
function AcceptAllFoot({ on, disabled, onToggle }: { on: boolean; disabled: boolean; onToggle: () => void }) {
  const toggle = () => {
    if (!disabled) onToggle();
  };
  return (
    <button
      type="button"
      role="switch"
      aria-checked={on}
      aria-disabled={disabled || undefined}
      className={cx('ca-mode-acceptall', on && 'is-on')}
      title={on ? ACCEPT_ALL_ON_TITLE : ACCEPT_ALL_OFF_TITLE}
      onMouseDown={(e) => e.preventDefault()}
      onKeyDown={(e) => {
        if ((e.key === ' ' || e.key === 'Enter') && bare(e) && !e.repeat) {
          e.preventDefault();
          e.stopPropagation();
          toggle();
        }
      }}
      onClick={toggle}
    >
      <Icon name="bolt" size={14} />
      <span className="ca-mode-acceptall-text">
        <span className="ca-mode-acceptall-title">Dangerously accept all</span>
        <span className="ca-mode-acceptall-detail">Codealong automatically allows tool calls for this session. Plans, questions, and links still ask.</span>
      </span>
      <span className={cx('ca-switch', on && 'is-on')} aria-hidden="true" />
    </button>
  );
}

/** The mode a session Codealong runs is in, as a chip in its box's foot that opens the modes its
 *  agent offers it (`modes`); picking one switches it (send.rs `switch_mode`). For hosted
 *  sessions (`acceptAll`), Codealong's per-session Accept all setting lives in the menu's foot so
 *  it doesn't take extra space in the composer footer; while on, the mode chip turns alert-tinted. */
export function ModeMenu({ mode, modes, acceptAll, disabled, onPick, onDone }: { mode: SessionMode | undefined; modes: SessionMode[]; acceptAll?: ModeAcceptAll; disabled: boolean; onPick: (id: string) => void; onDone: () => void }) {
  const options = modes
    .filter((m) => m.id)
    // Checked as the model menu's lines are (StartControls.tsx `agentLine`).
    .map((m) => ({ id: m.id!, text: `${m.label} ${m.detail}`, label: m.label, detail: m.detail, lead: <span className="ca-picker-check">{m.id === mode?.id ? <Icon name="check" size={14} /> : null}</span> }));
  const next = nextMode(modes, mode);
  const modeLabel = mode ? (mode.expected ? <span className="ca-mode-expected">{mode.label}</span> : mode.label) : null;
  const acceptOn = !!acceptAll?.on;
  const label = acceptOn ? (modeLabel ? <>{modeLabel} · Accepting all</> : 'Accepting all') : (modeLabel ?? 'Mode');
  const titleParts = [
    acceptOn ? 'Accept all is on (tool-call prompts are allowed automatically).' : '',
    mode ? modeSaid(mode) : '',
    keysIn(`Switch it${next ? ` (⇧⇥: ${next.label})` : ''}`),
  ].filter(Boolean);
  return (
    <BoxMenu
      kind="mode"
      sections={[{ key: 'modes', options }]}
      value={mode?.id ?? null}
      icon={acceptOn ? 'bolt' : mode ? iconOf(mode) : 'shield'}
      iconSize={11}
      chipClassName={acceptOn ? 'is-acceptall' : undefined}
      label={label}
      title={titleParts.join(' ')}
      disabled={disabled}
      placeholder="Mode"
      foot={acceptAll ? <AcceptAllFoot on={acceptAll.on} disabled={disabled} onToggle={acceptAll.onToggle} /> : undefined}
      onPick={(id) => {
        if (id !== mode?.id) onPick(id);
      }}
      onDone={onDone}
    />
  );
}

/** Fallback per-session Accept all toggle for hosted sessions without a switchable mode menu
 *  (e.g. unloaded sessions or harnesses with no mode picker). */
export function AcceptAllToggle({ on, disabled, onToggle }: { on: boolean; disabled: boolean; onToggle: () => void }) {
  return (
    <button
      type="button"
      className={cx('ca-quiet', 'ca-acceptall', on && 'is-on')}
      aria-pressed={on}
      disabled={disabled}
      title={on ? ACCEPT_ALL_ON_TITLE : ACCEPT_ALL_OFF_TITLE}
      onClick={onToggle}
    >
      <Icon name="bolt" size={11} />
      <span>{on ? 'Accepting all' : 'Accept all'}</span>
    </button>
  );
}

/** Composer footer controls for a session's harness mode and Codealong's per-session Accept all
 *  override (SessionReply.tsx). Owns the optimistic toggle state so toggling shows at once. */
export function ModeControls({
  session,
  mode,
  modes,
  switchesMode,
  disabled,
  onPickMode,
  onSwitch,
  onDone,
}: {
  session: Session;
  mode: SessionMode | undefined;
  modes: SessionMode[];
  switchesMode: boolean;
  disabled: boolean;
  onPickMode: (id: string) => void;
  onSwitch: (switched: Promise<string>, failed?: () => void) => void;
  onDone: () => void;
}) {
  const [acceptAllPicked, setAcceptAllPicked] = useState<boolean | null>(null);
  useEffect(() => setAcceptAllPicked(null), [session.key, session.acceptAll]);
  const acceptAllOn = acceptAllPicked ?? !!session.acceptAll;
  const canAcceptAll = !!session.hosted && !session.bot?.asksFirst;
  const toggleAcceptAll = () => {
    const next = !acceptAllOn;
    setAcceptAllPicked(next);
    onSwitch(setSessionAcceptAll(session.key, next), () => setAcceptAllPicked(null));
  };
  if (switchesMode) {
    return <ModeMenu mode={mode} modes={modes} acceptAll={canAcceptAll ? { on: acceptAllOn, onToggle: toggleAcceptAll } : undefined} disabled={disabled} onPick={onPickMode} onDone={onDone} />;
  }
  return (
    <>
      {session.live && session.mode && <ModeLabel mode={session.mode} small />}
      {canAcceptAll && <AcceptAllToggle on={acceptAllOn} disabled={disabled} onToggle={toggleAcceptAll} />}
    </>
  );
}

/** Read-only indicator for a hosted session with Accept all turned on (Details, AwayBox). */
export function AcceptAllBadge() {
  return (
    <span className="ca-acceptall-badge" title="Codealong is automatically allowing tool-call permission prompts for this session (plans, questions and links still ask).">
      <Icon name="bolt" size={11} />
      <span>Accepting all</span>
    </span>
  );
}
