// Delete… on a session (menus.ts `SessionCan.deleteSession`): asked first, saying what goes for
// good (sessionDelete.ts `deleteWords`), and listing any helpers (active or already archived) with
// every deletable one ticked to delete with it. Once you say Delete, it stays until that's done or
// turned down, which it says, as it says a session that's still running and so wasn't deleted;
// done, the window says what happened.

import { useEffect, useMemo, useState } from 'react';
import { archivedSessions, sessionDelete } from '../api';
import { count } from '../format';
import { errorText } from '../report';
import { allHelpersOf, canDeleteSession, deleteHelpersChoice, deleteWords, helperDeleteSummary, scheduleDeleteWarning, schedulesTargeting, stayedWithKeptParent, uncheckedHelpersNote } from '../sessionDelete';
import type { Lane, ScheduleItem, Session } from '../types';
import { Button, CheckBox, cx, Dialog, Icon, SessionGlyph } from './primitives';

const NO_LANES: readonly Lane[] = [];

export interface DeleteSessionDialogProps {
  session: Session;
  lanes?: readonly Lane[];
  schedules?: readonly ScheduleItem[];
  hasArchived?: boolean;
  now?: number;
  onClose: () => void;
  onDone: (said: string) => void;
}

export function DeleteSessionDialog({ session, lanes = NO_LANES, schedules, hasArchived = false, now, onClose, onDone }: DeleteSessionDialogProps) {
  const [openedAt] = useState(() => now ?? Date.now());
  const clock = now ?? openedAt;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [archivedHelpers, setArchivedHelpers] = useState<Session[]>([]);
  const [archivedErr, setArchivedErr] = useState<string | null>(null);
  const [kept, setKept] = useState<Set<string>>(() => new Set());

  const activeHelpers = useMemo(() => allHelpersOf(lanes, session.key), [lanes, session.key]);
  const parentSig = useMemo(() => [session.key, ...activeHelpers.map((h) => h.key)].join('\0'), [session.key, activeHelpers]);
  const [loadedSig, setLoadedSig] = useState<string | null>(null);
  const loading = hasArchived && loadedSig !== parentSig;

  useEffect(() => {
    if (!hasArchived) return;
    let live = true;
    const roots = parentSig.split('\0').filter(Boolean);
    archivedSessions({ helperParents: roots }).then(
      (page) => {
        if (!live) return;
        setArchivedHelpers(page.items.map((e) => e.session));
        setArchivedErr(null);
        setLoadedSig(parentSig);
      },
      (e: unknown) => {
        if (!live) return;
        setArchivedHelpers([]);
        setArchivedErr(`Couldn’t check archived helpers: ${errorText(e)}`);
        setLoadedSig(parentSig);
      },
    );
    return () => {
      live = false;
    };
  }, [hasArchived, parentSig]);

  const helpers = useMemo(() => allHelpersOf(lanes, session.key, hasArchived ? archivedHelpers : []), [lanes, session.key, hasArchived, archivedHelpers]);
  const stayed = useMemo(() => stayedWithKeptParent(helpers, kept), [helpers, kept]);
  const deletableKeys = useMemo(() => helpers.filter((h) => canDeleteSession(h)).map((h) => h.key), [helpers]);
  const chosen = useMemo(() => deleteHelpersChoice(helpers, kept), [helpers, kept]);
  const uncheckedNote = useMemo(() => uncheckedHelpersNote(helpers, kept, stayed), [helpers, kept, stayed]);
  const scheduleWarning = useMemo(() => scheduleDeleteWarning(schedulesTargeting(schedules, session.key)), [schedules, session.key]);
  const allChecked = deletableKeys.length > 0 && deletableKeys.every((k) => !kept.has(k));

  const toggle = (key: string) =>
    setKept((prev) => {
      const next = new Set(prev);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });

  const toggleAll = () => setKept(allChecked ? new Set(deletableKeys) : new Set());

  // While it's deleting, nothing goes back: it may yet be deleted, and what it comes to shows here.
  const back = () => !busy && onClose();
  const remove = () => {
    if (loading) return;
    setBusy(true);
    setError(null);
    const refused = (why: string) => {
      setBusy(false);
      setError(why);
    };
    const withHelpers = chosen.delete.length > 0 || chosen.keep.length > 0 ? chosen : undefined;
    sessionDelete(session.key, withHelpers).then(
      (r) => (r.done ? onDone(r.message) : refused(r.message)),
      (e: unknown) => refused(errorText(e)),
    );
  };

  const deleteLabel = chosen.delete.length > 0 ? `Delete ${count(1 + chosen.delete.length, 'session')}` : 'Delete';

  return (
    <Dialog
      className={cx('ca-renamedlg ca-sessiondelete', helpers.length > 0 && 'has-helpers')}
      title={`Delete “${session.title}”?`}
      lede={deleteWords(session)}
      busy={busy}
      onClose={back}
      onSubmit={remove}
      aside={error ? <span className="ca-form-error">{error}</span> : undefined}
      foot={
        <>
          <Button variant="ghost" size="sm" disabled={busy} onClick={back} autoFocus>
            Cancel
          </Button>
          <Button variant="primary" size="sm" type="submit" disabled={busy || loading}>
            {deleteLabel}
          </Button>
        </>
      }
    >
      {(scheduleWarning || helpers.length > 0 || archivedErr) && (
        <div className="ca-dialog-body ca-sessiondelete-helpers">
          {scheduleWarning && (
            <div className="ca-schedproblem" role="alert">
              <Icon name="alert" size={14} />
              <span>{scheduleWarning}</span>
            </div>
          )}
          {helpers.length > 0 && (
            <>
              <div className="ca-sessiondelete-head">
                <span className="ca-sessiondelete-heading">
                  {deletableKeys.length > 0
                    ? `Also delete ${deletableKeys.length === 1 ? 'its helper' : `its ${count(deletableKeys.length, 'helper')}`}`
                    : helpers.length === 1
                      ? 'Its helper'
                      : `Its ${count(helpers.length, 'helper')}`}
                </span>
                {deletableKeys.length > 1 && (
                  <button type="button" className="ca-sessiondelete-toggle" disabled={busy} onClick={toggleAll}>
                    {allChecked ? 'Select none' : 'Select all'}
                  </button>
                )}
              </div>
              <ul className="ca-sessiondelete-list" aria-label="Helpers">
                {helpers.map((h) => {
                  const deletable = canDeleteSession(h);
                  const stayedWith = stayed.get(h.key);
                  const summary = helperDeleteSummary(h, clock, deletable, stayedWith);
                  if (!deletable) {
                    return (
                      <li key={h.key}>
                        <div className="ca-idle-row ca-sessiondelete-row is-kept">
                          {deletableKeys.length > 0 && <span className="ca-sessiondelete-spacer" aria-hidden="true" />}
                          <SessionGlyph s={h} title="" />
                          <span className="ca-donehelpers-text">
                            <span className="ca-donehelpers-title">{h.title}</span>
                            <span className="ca-donehelpers-stands">{summary}</span>
                          </span>
                        </div>
                      </li>
                    );
                  }
                  const disabledByParent = stayedWith !== undefined;
                  const checked = !disabledByParent && !kept.has(h.key);
                  return (
                    <li key={h.key}>
                      <label className={cx('ca-idle-row ca-sessiondelete-row', (busy || disabledByParent) && 'is-disabled')}>
                        <CheckBox checked={checked} disabled={busy || disabledByParent} onChange={() => toggle(h.key)} />
                        <SessionGlyph s={h} title="" />
                        <span className="ca-donehelpers-text">
                          <span className="ca-donehelpers-title">{h.title}</span>
                          <span className="ca-donehelpers-stands">{summary}</span>
                        </span>
                      </label>
                    </li>
                  );
                })}
              </ul>
              {uncheckedNote && <p className="ca-sessiondelete-note">{uncheckedNote}</p>}
            </>
          )}
          {archivedErr && <p className="ca-sessiondelete-note">{archivedErr}</p>}
        </div>
      )}
    </Dialog>
  );
}
