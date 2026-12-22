// Delete on a schedule this version can't read (SchedulePanel.tsx `UnreadSchedulePanel`): asked
// first, as this version can't make it again. Once you say Delete, it stays until that's done or
// turned down, which it says; done, the window says so.

import { useState } from 'react';
import { scheduleOp } from '../api';
import { errorText } from '../report';
import { unreadName } from '../schedules';
import type { UnreadSchedule } from '../types';
import { Button, Dialog } from './primitives';

export function DeleteUnreadDialog({ id, item, onClose, onDone }: { id: string; item: UnreadSchedule; onClose: () => void; onDone: (said: string) => void }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // While it's deleting, nothing goes back: it may yet be deleted, and what it comes to shows here.
  const back = () => !busy && onClose();
  const remove = () => {
    setBusy(true);
    setError(null);
    scheduleOp({ op: 'remove-unread', id }).then(
      () => onDone(`Deleted “${unreadName(item)}”.`),
      (e: unknown) => {
        setBusy(false);
        setError(errorText(e));
      },
    );
  };
  return (
    <Dialog
      className="ca-renamedlg"
      title={`Delete “${unreadName(item)}”?`}
      lede="This version of Codealong can’t read it, so it can’t make it again once it’s deleted. If your machines share it, it goes from all of them. Left where it is, it’s kept for a version that can run it."
      busy={busy}
      onClose={back}
      onSubmit={remove}
      aside={error ? <span className="ca-form-error">{error}</span> : undefined}
      foot={
        <>
          <Button variant="ghost" size="sm" disabled={busy} onClick={back} autoFocus>
            Cancel
          </Button>
          <Button variant="primary" size="sm" type="submit" disabled={busy}>
            Delete
          </Button>
        </>
      }
    />
  );
}
