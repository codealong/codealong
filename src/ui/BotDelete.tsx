// Deleting a bot (bots.ts `deleteBot`): asked first, saying its session is marked done and its notes stay,
// and naming the schedules that wake it, which go with it, as the board has them now, so what's
// asked is what's deleted. From its row's menu it stands alone (MainDialogs.tsx `BotDialogHost`);
// from its settings it shows in their place, which stay as you left them, and Cancel or Escape
// goes back to them (BotDialog.tsx). Once you say Delete bot, it stays until that's done or turned
// down, which it says. A bot on another of your machines (`machine`) is deleted there, the schedules
// that wake it read from there first: until they're read, there's nothing to say yes to.

import { useEffect, useState } from 'react';
import { botOp, botSchedules } from '../api';
import { deleteBot, deleteWords, deleteWordsThere } from '../bots';
import { errorText } from '../report';
import type { Board, BotItem, Schedule } from '../types';
import { Button, Dialog } from './primitives';

export function BotDeleteDialog({ bot, board, machine, onBack, onDone }: { machine?: string; bot: BotItem; board: Board; onBack: () => void; onDone: (said: string) => void }) {
  const b = board.bots?.find((x) => x.id === bot.id) ?? bot;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [there, setThere] = useState<Schedule[] | null>(null);
  useEffect(() => {
    if (!machine) return;
    let live = true;
    botSchedules(bot.id).then(
      (wakes) => live && setThere(wakes),
      (e: unknown) => live && setError(errorText(e)),
    );
    return () => {
      live = false;
    };
  }, [bot.id, machine]);
  const reading = !!machine && !there;
  // While it's deleting, nothing goes back: it may yet be deleted, and what it comes to shows here.
  const back = () => !busy && onBack();
  const remove = () => {
    if (reading) return;
    setBusy(true);
    setError(null);
    (there ? botOp({ op: 'remove', id: b.id, with_schedules: true, shown: there.map((s) => s.id) }) : deleteBot(b, board.schedules, board.unreadSchedules)).then(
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
      lede={machine ? (there ? deleteWordsThere(b, machine, there) : `Reading what wakes it from ${machine}…`) : deleteWords(b, board.schedules, board.unreadSchedules)}
      busy={busy}
      onClose={back}
      onSubmit={remove}
      aside={error ? <span className="ca-form-error">{error}</span> : undefined}
      foot={
        <>
          <Button variant="ghost" size="sm" disabled={busy} onClick={back}>
            Cancel
          </Button>
          <Button variant="primary" size="sm" type="submit" autoFocus disabled={busy || reading}>
            Delete bot
          </Button>
        </>
      }
    />
  );
}
