// The + at the left of a message box's foot: a session's (SessionReply.tsx), New session's
// (NewSession.tsx), a bot's with no session (BotFace.tsx) and the quick panel's (Quick.tsx). It
// picks files in the system's own dialog and attaches them as a paste or a drop does
// (attachInput.ts).
//
// The bar, its peek and the sessions kept on the desktop have none. A dialog takes the keyboard, and
// most of those go away as they lose it; the quick panel would too, and is held up while its dialog
// is (quick.rs `Picking`). A paste or a drop attaches there.

import { useState } from 'react';
import { pickAttachments } from '../attachInput';
import { errorText } from '../report';
import type { Attachment } from '../types';
import { Icon } from './primitives';

/** Whether a dialog would put this window away (main.tsx says which it is on the page). */
function goesAway(): boolean {
  return ['is-bar', 'is-peek'].some((c) => document.documentElement.classList.contains(c));
}

export function AttachButton({ onAttached, onError, disabled = false }: { onAttached: (kept: Attachment[]) => void; onError: (why: string) => void; disabled?: boolean }) {
  const [picking, setPicking] = useState(false);
  if (goesAway()) return null;
  const pick = () => {
    setPicking(true);
    pickAttachments(onError)
      .then(
        (kept) => kept.length > 0 && onAttached(kept),
        (e: unknown) => onError(errorText(e)),
      )
      .finally(() => setPicking(false));
  };
  return (
    // The keyboard stays in the box.
    <button type="button" className="ca-composer-attach" aria-label="Attach files" title="Attach files, or paste or drop them here" disabled={disabled || picking} onMouseDown={(e) => e.preventDefault()} onClick={pick}>
      <Icon name="plus" size={16} />
    </button>
  );
}
