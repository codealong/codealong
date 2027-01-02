// Editable per-account defaults (mode, model, effort, start place) rendered inside the bottom
// status bar's hover card (`StatusBar.tsx`) and mirrored in Settings › Accounts
// (`AccountsSection.tsx`).

import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { currentModeOf, defaultsOf, kindIconOf, modeIconOf, resolvedEffortOf, shortModelLabel } from '../accountDefaults';
import { HARNESS_WORD } from '../harness';
import { effortLabel } from '../start';
import type { AccountDefaultChange, AccountDefaultSaved, AccountDefaults, DefaultModeOption, Harness, SecondaryMode, StartPlace } from '../types';
import { placeName } from './AccountsSection';
import { cx, Icon } from './primitives';
import { useDismiss } from './useDismiss';

/** Key-order-independent JSON representation for comparing `AccountDefaults` across `calls!`
 *  answers (alphabetically sorted keys) and board pushes (struct field order). */
function stableJson(value: unknown): string {
  if (value === null || typeof value !== 'object') return JSON.stringify(value);
  if (Array.isArray(value)) return `[${value.map(stableJson).join(',')}]`;
  const obj = value as Record<string, unknown>;
  const keys = Object.keys(obj).sort();
  return `{${keys.map((k) => `${JSON.stringify(k)}:${stableJson(obj[k])}`).join(',')}}`;
}

/** Optimistic per-account defaults overlay kept after a hover-card save until the board's next
 *  snapshot either matches what was saved or moves past what the board held when the save ran. */
export function useAccountDefaults(
  boardDefaults: readonly AccountDefaults[] | undefined,
  onSaveDefault?: (account: string, change: AccountDefaultChange) => Promise<AccountDefaultSaved>,
) {
  const [saved, setSaved] = useState<Record<string, { defaults: AccountDefaults; fromBoard: string; savedKey: string }>>({});
  const boardRef = useRef(boardDefaults);
  boardRef.current = boardDefaults;
  useEffect(() => {
    if (!boardDefaults) return;
    setSaved((prev) => {
      const keys = Object.keys(prev);
      if (keys.length === 0) return prev;
      let changed = false;
      const next = { ...prev };
      for (const k of keys) {
        const liveKey = stableJson(defaultsOf(boardDefaults, k) ?? null);
        if (liveKey === prev[k].savedKey || liveKey !== prev[k].fromBoard) {
          delete next[k];
          changed = true;
        }
      }
      return changed ? next : prev;
    });
  }, [boardDefaults]);
  const defaultsFor = (account: string) => saved[account]?.defaults ?? defaultsOf(boardDefaults, account);
  const saveDefault = onSaveDefault
    ? async (account: string, change: AccountDefaultChange) => {
        const fromBoard = stableJson(defaultsOf(boardRef.current, account) ?? null);
        const res = await onSaveDefault(account, change);
        setSaved((prev) => ({ ...prev, [account]: { defaults: res.defaults, fromBoard, savedKey: stableJson(res.defaults) } }));
        return res;
      }
    : undefined;
  return { defaultsFor, saveDefault };
}

/** Compact or full mode segmented radio group: in `compact` (the 360px hover card) inactive
 *  options show only their icon and the chosen one expands to show its name; in `full` (Settings
 *  › Accounts Edit form) every option shows icon + name. */
export function ModeSeg({
  modes,
  value,
  compact = false,
  disabled = false,
  labelledBy,
  onPick,
  onHover,
}: {
  modes: readonly DefaultModeOption[];
  value: string | null;
  compact?: boolean;
  disabled?: boolean;
  labelledBy?: string;
  onPick: (id: string) => void;
  onHover?: (mode: DefaultModeOption | null) => void;
}) {
  return (
    <div
      className={cx('ca-segctl', 'ca-modeseg', compact && 'is-compact')}
      role="radiogroup"
      aria-labelledby={labelledBy}
      aria-label={labelledBy ? undefined : 'Default mode'}
      onMouseLeave={() => onHover?.(null)}
    >
      {modes.map((m) => {
        const on = value === m.id;
        const skips = m.kind === 'skips';
        return (
          <button
            key={m.id}
            type="button"
            role="radio"
            aria-checked={on}
            aria-label={compact && !on ? m.label : undefined}
            className={cx(on && 'is-on', skips && 'is-skips')}
            title={compact ? `${m.label}: ${m.detail}` : m.detail}
            disabled={disabled}
            onMouseEnter={() => onHover?.(m)}
            onFocus={() => onHover?.(m)}
            onBlur={() => onHover?.(null)}
            onClick={() => {
              if (!on) onPick(m.id);
            }}
          >
            <Icon name={modeIconOf(m)} size={12} />
            {(!compact || on) && <span className="ca-modeseg-label">{m.label}</span>}
          </button>
        );
      })}
    </div>
  );
}

/** Quiet read-only line when another program keeps its own mode (e.g. Cursor desktop app). */
export function SecondaryModeLine({ mode }: { mode: SecondaryMode }) {
  const skips = mode.kind === 'skips';
  return (
    <div className="ca-defaults-elsewhere">
      <span>{mode.surface}:</span>
      <b className={cx(skips && 'is-skips')}>
        <Icon name={kindIconOf(mode.kind)} size={11} />
        {mode.label}
      </b>
      <span>· {mode.hint}</span>
    </div>
  );
}

/** Pinned portal model picker for the hover card: opens downward by default (keeping Mode and
 *  Usage in sight), caps height with scroll for long lists, and flips upward when near the
 *  viewport's bottom edge. Escape closes only this menu while leaving the hover card open. */
function ModelPicker({
  harness,
  defaults: d,
  disabled,
  onPick,
  onOpenChange,
}: {
  harness: Harness;
  defaults: AccountDefaults;
  disabled: boolean;
  onPick: (model: string | null) => void;
  onOpenChange: (open: boolean) => void;
}) {
  const [open, setOpen] = useState(false);
  const btnRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);

  const setMenuOpen = (next: boolean) => {
    setOpen(next);
    onOpenChange(next);
  };

  useEffect(() => () => onOpenChange(false), [onOpenChange]);

  useDismiss(menuRef, () => {
    setMenuOpen(false);
    btnRef.current?.focus();
  }, {
    when: open,
    keys: 'escape',
    inside: (t) => !!btnRef.current?.contains(t),
  });

  useLayoutEffect(() => {
    if (!open) return;
    const btn = btnRef.current;
    const menu = menuRef.current;
    if (!btn || !menu) return;
    const rect = btn.getBoundingClientRect();
    const pad = 8;
    const gap = 4;
    const spaceBelow = window.innerHeight - rect.bottom - pad - gap;
    const spaceAbove = rect.top - pad - gap;
    menu.style.width = `${rect.width}px`;
    menu.style.left = `${Math.max(pad, Math.min(rect.left, window.innerWidth - rect.width - pad))}px`;
    const natural = menu.scrollHeight;
    const maxCap = 260;
    const flipUp = spaceBelow < Math.min(natural, 160) && spaceAbove > spaceBelow;
    if (flipUp) {
      const h = Math.max(80, Math.min(maxCap, spaceAbove));
      menu.style.maxHeight = `${h}px`;
      menu.style.top = `${Math.max(pad, rect.top - Math.min(natural, h) - gap)}px`;
    } else {
      const h = Math.max(80, Math.min(maxCap, spaceBelow));
      menu.style.maxHeight = `${h}px`;
      menu.style.top = `${rect.bottom + gap}px`;
    }
  }, [open, d.models.length, d.model]);

  const currentLabel = d.model ? shortModelLabel(d.modelLabel ?? d.model) : 'Default';
  const listedIds = new Set(d.models.map((m) => m.id));
  const extraCurrent = d.model && !listedIds.has(d.model) ? [{ id: d.model, label: d.modelLabel ?? d.model, detail: 'Current setting' }] : [];
  const options = [
    { id: null as string | null, label: 'Default', detail: `${HARNESS_WORD[harness]} picks` },
    ...extraCurrent,
    ...d.models.map((m) => ({ id: m.id as string | null, label: shortModelLabel(m.label), detail: m.detail ?? undefined })),
  ];

  return (
    <>
      <button
        ref={btnRef}
        type="button"
        className="ca-defaults-model"
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-label={`Default model: ${currentLabel}`}
        disabled={disabled}
        onClick={() => setMenuOpen(!open)}
      >
        <span>{currentLabel}</span>
        <Icon name="chevron-down" size={12} />
      </button>
      {open &&
        createPortal(
          <div ref={menuRef} className="ca-picker ca-defaults-menu" role="listbox" aria-label="Default model">
            <div className="ca-picker-list">
              {options.map((o) => {
                const chosen = (d.model ?? null) === o.id;
                return (
                  <button
                    key={o.id ?? '__default'}
                    type="button"
                    role="option"
                    aria-selected={chosen}
                    className={cx('ca-picker-opt', chosen && 'is-chosen')}
                    onClick={() => {
                      setMenuOpen(false);
                      if (!chosen) onPick(o.id);
                    }}
                  >
                    <span className="ca-picker-check">{chosen ? <Icon name="check" size={13} /> : null}</span>
                    <span className="ca-picker-title">{o.label}</span>
                    {o.detail && <span className="ca-picker-detail">{o.detail}</span>}
                  </button>
                );
              })}
            </div>
          </div>,
          document.body,
        )}
    </>
  );
}

/** Compact inline effort step bar inside the hover card (zero nested popups). */
function EffortStepsRow({
  harness,
  defaults: d,
  disabled,
  onPick,
}: {
  harness: Harness;
  defaults: AccountDefaults;
  disabled: boolean;
  onPick: (effort: string | null) => void;
}) {
  const [over, setOver] = useState<string | null>(null);
  const resolved = resolvedEffortOf(harness, d);
  if (!resolved.takesEffort) {
    return <span className="ca-defaults-quiet">{resolved.note}</span>;
  }
  const activeId = resolved.value ?? resolved.inherited;
  const at = resolved.levels.findIndex((e) => e.id === activeId);
  const shown = effortLabel(resolved.all, over ?? activeId);
  const long = resolved.levels.length > 5;
  return (
    <div
      className={cx('ca-effort', resolved.value === null && 'is-own', long && 'is-long')}
      role="radiogroup"
      aria-label="Default effort"
      onMouseLeave={() => setOver(null)}
    >
      <button
        type="button"
        role="radio"
        aria-checked={resolved.value === null}
        className="ca-effort-own"
        disabled={disabled}
        title={resolved.inherited ? `Inherit default (${effortLabel(resolved.all, resolved.inherited)})` : 'Inherit account’s own config'}
        onMouseEnter={() => setOver(null)}
        onClick={() => {
          if (resolved.value !== null) onPick(null);
        }}
      >
        Default
      </button>
      <span className="ca-effort-steps">
        {resolved.levels.map((e, i) => (
          <button
            key={e.id}
            type="button"
            role="radio"
            aria-checked={resolved.value === e.id}
            className={cx('ca-effort-step', i <= at && 'is-in')}
            disabled={disabled}
            title={e.label}
            onMouseEnter={() => setOver(e.id)}
            onClick={() => {
              if (resolved.value !== e.id) onPick(e.id);
            }}
          >
            <span className="ca-effort-word">{e.label}</span>
          </button>
        ))}
      </span>
      {shown && (
        <span className={cx('ca-effort-said', over === null && resolved.value === null && 'is-quiet')} aria-hidden="true">
          {shown}
        </span>
      )}
      {resolved.tag && <span className={cx('ca-effort-from', resolved.tag === 'override' && 'is-own')}>{resolved.tag}</span>}
    </div>
  );
}

interface SaveNotice {
  savedTo: string;
  /** Prior setting to revert to, or null when the previous native config had no matching preset. */
  undo: AccountDefaultChange | null;
  reverted?: boolean;
}

export interface AccountDefaultsSectionProps {
  account: string;
  harness: Harness;
  defaults: AccountDefaults;
  terminal: string;
  onSave: (account: string, change: AccountDefaultChange) => Promise<AccountDefaultSaved>;
  onPinChange: (pinned: boolean) => void;
}

/** The `DEFAULTS` block inside the bottom status bar's `UsageCard`: Mode, Model, Effort, Starts in,
 *  with direct one-click save and inline Undo. */
export function AccountDefaultsSection({ account, harness, defaults: d, terminal, onSave, onPinChange }: AccountDefaultsSectionProps) {
  const [hoveredMode, setHoveredMode] = useState<DefaultModeOption | null>(null);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<SaveNotice | null>(null);
  const [error, setError] = useState<string | null>(null);

  const commit = async (change: AccountDefaultChange, undo: AccountDefaultChange | null, reverted = false) => {
    setBusy(true);
    setError(null);
    try {
      const res = await onSave(account, change);
      setNotice({ savedTo: res.savedTo, undo, reverted });
    } catch (e) {
      setError(String(e).replace(/^Error:\s*/, ''));
    } finally {
      setBusy(false);
    }
  };

  const activeMode = currentModeOf(d);
  const previewMode = hoveredMode ?? activeMode;
  const activeStart: StartPlace | null = d.start ?? d.startPlaces[0] ?? null;

  const pickMode = (id: string) => {
    // Only offer Undo when the previous setting matched a known preset we can faithfully write back.
    const undo: AccountDefaultChange | null = activeMode ? { field: 'mode', value: activeMode.id } : null;
    void commit({ field: 'mode', value: id }, undo);
  };

  const pickModel = (model: string | null) => {
    const undo: AccountDefaultChange = { field: 'model', value: d.model ?? null };
    void commit({ field: 'model', value: model }, undo);
  };

  const pickEffort = (effort: string | null) => {
    const undo: AccountDefaultChange = { field: 'effort', value: d.effort ?? null };
    void commit({ field: 'effort', value: effort }, undo);
  };

  const pickStart = (place: StartPlace) => {
    const undo: AccountDefaultChange = { field: 'start', value: d.start ?? null };
    void commit({ field: 'start', value: place }, undo);
  };

  const handleUndo = () => {
    if (!notice?.undo || busy) return;
    const back = notice.undo;
    const currentUndo: AccountDefaultChange =
      back.field === 'mode'
        ? { field: 'mode', value: d.mode ?? back.value }
        : back.field === 'model'
          ? { field: 'model', value: d.model ?? null }
          : back.field === 'effort'
            ? { field: 'effort', value: d.effort ?? null }
            : { field: 'start', value: d.start ?? null };
    void commit(back, currentUndo, true);
  };

  return (
    <div className="ca-defaults">
      <div className="ca-defaults-head">
        <span className="ca-label">Defaults</span>
        {error ? (
          <span className="ca-defaults-status is-error" role="alert" title={error}>
            {error}
          </span>
        ) : busy ? (
          <span className="ca-defaults-status">Saving…</span>
        ) : notice ? (
          <span className="ca-defaults-status is-saved" role="status">
            <Icon name="check" size={11} stroke={2} />
            <span className="ca-defaults-path" title={notice.savedTo}>
              {notice.reverted ? `Reverted in ${notice.savedTo}` : `Saved to ${notice.savedTo}`}
            </span>
            {!notice.reverted && notice.undo && (
              <button type="button" className="ca-linkbtn" onClick={handleUndo}>
                Undo
              </button>
            )}
          </span>
        ) : (
          <span className="ca-defaults-status">For new sessions</span>
        )}
      </div>

      {d.modes.length > 0 && (
        <>
          <span className="ca-defaults-label ca-defaults-row-top" id={`ca-def-mode-${account}`}>
            Mode
          </span>
          <div className="ca-defaults-mode">
            <ModeSeg
              modes={d.modes}
              value={d.mode ?? null}
              compact
              disabled={busy}
              labelledBy={`ca-def-mode-${account}`}
              onPick={pickMode}
              onHover={setHoveredMode}
            />
            {previewMode ? (
              <div className={cx('ca-defaults-said', previewMode.kind === 'skips' && 'is-skips')} title={previewMode.detail}>
                {hoveredMode && hoveredMode.id !== activeMode?.id && <strong>{hoveredMode.label}</strong>}
                {previewMode.detail}
              </div>
            ) : (
              <div className="ca-defaults-said">Not set — uses harness default (pick a mode to save)</div>
            )}
            {d.secondaryMode && <SecondaryModeLine mode={d.secondaryMode} />}
          </div>
        </>
      )}

      {d.modelSource && (
        <>
          <span className="ca-defaults-label">Model</span>
          <ModelPicker harness={harness} defaults={d} disabled={busy} onPick={pickModel} onOpenChange={onPinChange} />
        </>
      )}

      <span className="ca-defaults-label">Effort</span>
      <EffortStepsRow harness={harness} defaults={d} disabled={busy} onPick={pickEffort} />

      {d.startPlaces.length > 1 && (
        <>
          <span className="ca-defaults-label" id={`ca-def-start-${account}`}>
            Starts in
          </span>
          <div className="ca-segctl" role="radiogroup" aria-labelledby={`ca-def-start-${account}`}>
            {d.startPlaces.map((p) => {
              const on = activeStart === p;
              return (
                <button
                  key={p}
                  type="button"
                  role="radio"
                  aria-checked={on}
                  className={on ? 'is-on' : undefined}
                  disabled={busy}
                  onClick={() => {
                    if (!on) pickStart(p);
                  }}
                >
                  {placeName(p, terminal)}
                </button>
              );
            })}
          </div>
        </>
      )}
    </div>
  );
}

/** Read-only rows in Settings › Accounts (`<dl className="ca-kv">`) mirroring default mode and
 *  default model with their native file provenance. */
export function AccountDefaultsRows({ defaults: d }: { defaults?: AccountDefaults | null }) {
  if (!d) return null;
  const activeMode = currentModeOf(d);
  const showMode = d.modes.length > 0 || !!d.secondaryMode;
  const showModel = !!d.modelSource;
  return (
    <>
      {showMode && (
        <>
          <dt>Default mode</dt>
          <dd className="ca-acct-default-wrap">
            {d.modes.length > 0 && (
              <div className="ca-acct-default">
                {activeMode ? (
                  <span className={cx('ca-mode', activeMode.kind === 'skips' && 'is-skips')} title={activeMode.detail}>
                    <Icon name={modeIconOf(activeMode)} size={12} />
                    <span className="ca-mode-name">{activeMode.label}</span>
                  </span>
                ) : (
                  <span className="ca-acct-from">Not set</span>
                )}
                {d.modeSource && <span className="ca-acct-from">{d.modeSource}</span>}
              </div>
            )}
            {d.secondaryMode && <SecondaryModeLine mode={d.secondaryMode} />}
          </dd>
        </>
      )}
      {showModel && (
        <>
          <dt>Default model</dt>
          <dd className="ca-acct-default">
            <span>{d.model ? shortModelLabel(d.modelLabel ?? d.model) : 'Default'}</span>
            {d.modelSource && <span className="ca-acct-from">{d.modelSource}</span>}
          </dd>
        </>
      )}
    </>
  );
}

/** Default mode field inside Settings › Accounts Edit form. */
export function AccountModeField({
  defaults: d,
  value,
  onChange,
}: {
  defaults?: AccountDefaults | null;
  value: string | null;
  onChange: (id: string) => void;
}) {
  if (!d?.modes.length) return null;
  const current = d.modes.find((m) => m.id === value) ?? currentModeOf(d);
  return (
    <div className="ca-field">
      <span id="ca-acct-mode">Default mode</span>
      <ModeSeg modes={d.modes} value={value} labelledBy="ca-acct-mode" onPick={onChange} />
      <small>
        {current ? `${current.detail}. ` : 'Not set — harness default applies. '}
        {d.modeSource ? `Written to ${d.modeSource}.` : ''}
      </small>
      {d.secondaryMode && <SecondaryModeLine mode={d.secondaryMode} />}
    </div>
  );
}

/** Default model field inside Settings › Accounts Edit form. */
export function AccountModelField({
  harness,
  defaults: d,
  value,
  onChange,
}: {
  harness: Harness;
  defaults?: AccountDefaults | null;
  value: string | null;
  onChange: (model: string | null) => void;
}) {
  if (!d?.modelSource) return null;
  const listedIds = new Set(d.models.map((m) => m.id));
  const extra = value && !listedIds.has(value) ? [{ id: value, label: d.modelLabel ?? value }] : [];
  return (
    <div className="ca-field">
      <label htmlFor="ca-acct-model">Default model</label>
      <div className="ca-acct-model-select">
        <select
          id="ca-acct-model"
          value={value ?? ''}
          onChange={(e) => onChange(e.target.value || null)}
        >
          <option value="">Default ({HARNESS_WORD[harness]} picks)</option>
          {extra.map((m) => (
            <option key={m.id} value={m.id}>
              {shortModelLabel(m.label)}
            </option>
          ))}
          {d.models.map((m) => (
            <option key={m.id} value={m.id}>
              {shortModelLabel(m.label)}
            </option>
          ))}
        </select>
      </div>
      <small>Written to {d.modelSource}.</small>
    </div>
  );
}
