// Deleting a bot (bots.ts `deleteBot`): asked first, saying its session goes on and its notes stay,
// and naming the schedules that wake it, which go with it, as the board has them now, so what's
// asked is what's deleted. From its row's menu it stands alone (MainDialogs.tsx `BotDialogHost`);
// from its settings it shows in their place, which stay as you left them, and Cancel or Escape
// goes back to them (BotDialog.tsx).

import { useState } from 'react';
import { deleteBot, deleteWords } from '../bots';
import { errorText } from '../report';
import type { Board, BotItem } from '../types';
import { Button, Dialog } from './primitives';

export function BotDeleteDialog({ bot, board, onBack, onDone }: { bot: BotItem; board: Board; onBack: () => void; onDone: (said: string) => void }) {
  const b = board.bots?.find((x) => x.id === bot.id) ?? bot;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const remove = () => {
    setBusy(true);
    setError(null);
    deleteBot(b, board.schedules).then(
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
      lede={deleteWords(b, board.schedules)}
      busy={busy}
      onClose={onBack}
      onSubmit={remove}
      aside={error ? <span className="ca-form-error">{error}</span> : undefined}
      foot={
        <>
          <Button variant="ghost" size="sm" onClick={onBack}>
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
