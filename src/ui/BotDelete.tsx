// Deleting a bot (bots.ts `deleteBot`): asked first, saying its session is marked done and its notes stay,
// and naming the schedules that wake it, which go with it, as the board has them now, so what's
// asked is what's deleted. From its row's menu it stands alone (MainDialogs.tsx `BotDialogHost`);
// from its settings it shows in their place, which stay as you left them, and Cancel or Escape
// goes back to them (BotDialog.tsx). Once you say Delete bot, it stays until that's done or turned
// down, which it says.

import { useState } from 'react';
import { deleteBot, deleteWords } from '../bots';
import { errorText } from '../report';
import type { Board, BotItem } from '../types';
import { Button, Dialog } from './primitives';

export function BotDeleteDialog({ bot, board, onBack, onDone }: { bot: BotItem; board: Board; onBack: () => void; onDone: (said: string) => void }) {
  const b = board.bots?.find((x) => x.id === bot.id) ?? bot;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // While it's deleting, nothing goes back: it may yet be deleted, and what it comes to shows here.
  const back = () => !busy && onBack();
  const remove = () => {
    setBusy(true);
    setError(null);
    deleteBot(b, board.schedules, board.unreadSchedules).then(
      () => onDone(`Deleted ${b.name}.`),
      (e: unknown) => {
        setBusy(false);
        setError(errorText(e));
      },
    );
  };
  return (
    <Dialog
      className="ca-renamedlg ca-botdelete"
      title={`Delete ${b.name}?`}
      lede={deleteWords(b, board.schedules, board.unreadSchedules)}
      busy={busy}
      onClose={back}
      onSubmit={remove}
      aside={error ? <span className="ca-form-error">{error}</span> : undefined}
      foot={
        <>
          <Button variant="ghost" size="sm" disabled={busy} onClick={back}>
            Cancel
          </Button>
          <Button variant="primary" size="sm" type="submit" autoFocus disabled={busy}>
            Delete bot
          </Button>
        </>
      }
    />
  );
}
