// Delete… on a session (menus.ts `SessionCan.deleteSession`): asked first, saying what goes for
// good (sessionDelete.ts `deleteWords`). Once you say Delete, it stays until that's done or turned
// down, which it says, as it says a session that's still running and so wasn't deleted; done, the
// window says what happened.

import { useState } from 'react';
import { sessionDelete } from '../api';
import { errorText } from '../report';
import { deleteWords } from '../sessionDelete';
import type { Session } from '../types';
import { Button, Dialog } from './primitives';

export function DeleteSessionDialog({ session, onClose, onDone }: { session: Session; onClose: () => void; onDone: (said: string) => void }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // While it's deleting, nothing goes back: it may yet be deleted, and what it comes to shows here.
  const back = () => !busy && onClose();
  const remove = () => {
    setBusy(true);
    setError(null);
    const refused = (why: string) => {
      setBusy(false);
      setError(why);
    };
    sessionDelete(session.key).then(
      (r) => (r.done ? onDone(r.message) : refused(r.message)),
      (e: unknown) => refused(errorText(e)),
    );
  };
  return (
    <Dialog
      className="ca-renamedlg ca-sessiondelete"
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
          <Button variant="primary" size="sm" type="submit" disabled={busy}>
            Delete
          </Button>
        </>
      }
    />
  );
}
