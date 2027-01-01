// The + at the left of a message box's foot: a session's (SessionReply.tsx), New session's
// (NewSession.tsx) and a bot's with no session (BotFace.tsx). It picks files in the system's own
// dialog and attaches them as a paste or a drop does (attachInput.ts).
//
// The windows that float over other apps have none: the bar, its peek, the quick panel and the
// sessions kept on the desktop. A dialog takes the keyboard, and most of those go away as they lose
// it. A paste or a drop attaches there.

import { useState } from 'react';
import { pickAttachments } from '../attachInput';
import { errorText } from '../report';
import type { Attachment } from '../types';
import { Icon } from './primitives';

/** Whether this window floats (main.tsx says which it is on the page). */
function floats(): boolean {
  return ['is-bar', 'is-peek', 'is-quick'].some((c) => document.documentElement.classList.contains(c));
}

export function AttachButton({ onAttached, onError, disabled = false }: { onAttached: (kept: Attachment[]) => void; onError: (why: string) => void; disabled?: boolean }) {
  const [picking, setPicking] = useState(false);
  if (floats()) return null;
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
