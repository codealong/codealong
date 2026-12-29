// Privacy level card and per-account privacy breakdown for Settings › Accounts, plus the
// privacy section rendered inside the status bar's UsageCard hover popover.
import { useState } from 'react';
import { fixPrivacy, setPrivacyLevel } from '../api';
import {
  afterFix,
  canFix,
  cardTitle,
  checkRequired,
  effectiveLevel,
  failingChecks,
  fixButtonLabel,
  fixUrl,
  optionalChecks,
  PRIVACY_LEVELS,
  privacyLevelInfo,
  privacyLevelLabel,
  readNote,
} from '../training';
import type { Config, PrivacyCheck, PrivacyLevel, Training } from '../types';
import { Button, cx, Icon, Seg } from './primitives';

/** Top card in Settings › Accounts: picks global `[privacy] level`, shows what that level checks
 *  and any feature tradeoffs, and offers a 1-click "Fix all" button when accounts fall short. */
export function PrivacyLevelCard({
  cfg,
  training,
  disabled,
  onChanged,
  onError,
}: {
  cfg: Config | null;
  training?: Training[];
  disabled: boolean;
  onChanged: () => void;
  onError: (msg: string | null) => void;
}) {
  const [busy, setBusy] = useState(false);
  const [statusNote, setStatusNote] = useState<string | null>(null);
  if (!cfg) return null;

  const level: PrivacyLevel = cfg.privacy?.level ?? 'private';
  const info = privacyLevelInfo(level);
  const fixable = (training ?? []).filter((t) => canFix(t));

  const pick = async (next: PrivacyLevel) => {
    setBusy(true);
    setStatusNote(null);
    onError(null);
    try {
      await setPrivacyLevel(next);
      onChanged();
    } catch (e) {
      onError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const fixAll = async () => {
    if (fixable.length === 0) return;
    setBusy(true);
    setStatusNote(null);
    onError(null);
    const failed: string[] = [];
    let fixedCount = 0;
    try {
      for (const t of fixable) {
        try {
          const after = await fixPrivacy(t.account);
          const why = afterFix(after);
          if (why) failed.push(why);
          else fixedCount++;
        } catch (e) {
          failed.push(`${t.account}: ${String(e)}`);
        }
      }
      if (failed.length > 0) onError(failed.join(' '));
      if (fixedCount > 0) {
        setStatusNote(
          `Applied privacy settings to ${fixedCount} ${fixedCount === 1 ? 'account' : 'accounts'}. Restart running sessions for changes to take effect.`,
        );
      }
      onChanged();
    } finally {
      setBusy(false);
    }
  };

  const options = PRIVACY_LEVELS.map((l) => ({ id: l.id, label: l.label }));

  return (
    <div className="ca-ucard ca-acct ca-privacy-card">
      <div className="ca-ucard-head">
        <span className="ca-ucard-name">Privacy checks</span>
      </div>
      <p className="ca-privacy-intro">
        Codealong checks each account’s provider and local harness settings against this level and flags any that fall short. Boundaries can set their own level in Settings › Boundaries.
      </p>
      <fieldset className="ca-privacy-fieldset" disabled={disabled || busy}>
        <legend className="ca-sr">Default privacy check level</legend>
        <div className="ca-privacy-picker">
          <Seg labelledBy="ca-privacy-level-label" options={options} value={level} onPick={(v) => void pick(v)} />
        </div>
        <p className="ca-privacy-summary" id="ca-privacy-level-label">
          {info.summary}
        </p>
        {info.tradeoff && (
          <p className="ca-privacy-tradeoff">
            <Icon name="alert" size={13} stroke={2} />
            <span>{info.tradeoff}</span>
          </p>
        )}
      </fieldset>
      {fixable.length > 0 && (
        <div className="ca-privacy-bulk">
          <span>
            {fixable.length} {fixable.length === 1 ? 'account falls' : 'accounts fall'} short of {info.label} (or its boundary’s level).
          </span>
          <Button size="sm" variant="primary" icon="shield-check" disabled={disabled || busy} onClick={() => void fixAll()}>
            Fix {fixable.length === 1 ? '1 account' : `${fixable.length} accounts`}
          </Button>
        </div>
      )}
      {statusNote && (
        <p className="ca-privacy-status" role="status">
          {statusNote}
        </p>
      )}
    </div>
  );
}

function checkTone(c: PrivacyCheck, required: boolean): { icon: 'check' | 'shield-off' | 'alert' | 'info-circle'; cls: string } {
  if (!required) return { icon: 'info-circle', cls: 'is-opt' };
  if (c.state === 'off') return { icon: 'check', cls: 'is-ok' };
  if (c.state === 'unknown') return { icon: 'alert', cls: 'is-unknown' };
  return { icon: 'shield-off', cls: 'is-attn' };
}

/** Per-account Privacy row inside `<dl className="ca-kv">` in Settings › Accounts. */
export function AccountPrivacyRow({ training: t, now }: { training: Training; now: number }) {
  const level = effectiveLevel(t);
  const checks = t.checks ?? [];
  const read = readNote(t, now);

  if (checks.length === 0) {
    return (
      <>
        <dt>Training</dt>
        <dd className="ca-acct-training">
          {t.note.replace(/`/g, '')}
          {read && <span className="ca-acct-training-read">{read}</span>}
        </dd>
      </>
    );
  }

  const required = checks.filter((c) => checkRequired(c, level));
  const optional = optionalChecks(t);

  return (
    <>
      <dt>Privacy</dt>
      <dd className="ca-acct-privacy">
        <div className="ca-acct-privacy-head">
          <span>
            Level: <strong>{privacyLevelLabel(level)}</strong>
            {t.boundary ? ` (from ${t.boundary} boundary)` : ''}
          </span>
        </div>
        <ul className="ca-privacy-list">
          {required.map((c) => {
            const { icon, cls } = checkTone(c, true);
            return (
              <li key={c.id} className={cx('ca-privacy-item', cls)}>
                <Icon name={icon} size={13} stroke={2} />
                <span className="ca-privacy-item-body">
                  <strong className="ca-privacy-item-label">{c.label}:</strong> {c.note.replace(/`/g, '')}
                </span>
              </li>
            );
          })}
          {optional.map((c) => {
            const { icon, cls } = checkTone(c, false);
            const detail =
              c.state === 'off'
                ? c.note.replace(/`/g, '')
                : `${c.sideEffect ?? c.note.replace(/`/g, '')} Checked at ${privacyLevelLabel(c.level)}.`;
            return (
              <li key={c.id} className={cx('ca-privacy-item', cls)}>
                <Icon name={icon} size={13} stroke={2} />
                <span className="ca-privacy-item-body">
                  <strong className="ca-privacy-item-label">{c.label}</strong> ({c.state === 'off' ? 'off' : 'optional'}): {detail}
                </span>
              </li>
            );
          })}
        </ul>
        {read && <span className="ca-acct-training-read">{read}</span>}
      </dd>
    </>
  );
}

/** Flagged privacy block rendered inside the status bar's `UsageCard` hover popover. */
export function UsageCardPrivacy({
  training: t,
  now,
  onFix,
  onOpenUrl,
}: {
  training: Training;
  now: number;
  onFix?: (account: string) => void;
  onOpenUrl?: (url: string) => void;
}) {
  const failing = failingChecks(t);
  const read = readNote(t, now);
  const fixable = canFix(t);
  const url = fixUrl(t);

  return (
    <div className="ca-training">
      <div className="ca-training-title">
        <Icon name="shield-off" size={14} stroke={2} />
        <span>{cardTitle(t)}</span>
      </div>
      {failing.length <= 1 ? (
        <div className="ca-training-text">{(failing[0]?.note ?? t.note).replace(/`/g, '')}</div>
      ) : (
        <ul className="ca-training-list">
          {failing.map((c) => (
            <li key={c.id}>
              <strong>{c.label}:</strong> {c.note.replace(/`/g, '')}
            </li>
          ))}
        </ul>
      )}
      {t.boundary && (
        <div className="ca-training-asof">
          {privacyLevelLabel(effectiveLevel(t))} level from {t.boundary} boundary
        </div>
      )}
      {read && <div className="ca-training-asof">{read}</div>}
      {(url || fixable) && (
        <div className="ca-training-foot">
          {url && (
            <Button size="sm" variant={fixable ? 'secondary' : 'primary'} icon="external" onClick={() => onOpenUrl?.(url)}>
              Open settings
            </Button>
          )}
          {fixable && (
            <Button size="sm" variant="primary" onClick={() => onFix?.(t.account)}>
              {fixButtonLabel(t)}
            </Button>
          )}
        </div>
      )}
    </div>
  );
}
