// Puts an existing session under a bot as its helper (calls.rs `attach_bot_session`): opened from
// a session's menu (`Put under bot`) or by dragging a session row onto a bot's face or row in
// Sessions. Optionally includes a short handoff note and wakes the bot now; unticking Wake attaches
// quietly so the bot learns of it on its next turn end or scheduled wake.

import { useState } from 'react';
import { attachBotSession } from '../api';
import { errorText } from '../report';
import type { BotItem, Lane, Session } from '../types';
import { Button, CheckBox, Dialog } from './primitives';

interface BotAttachDialogProps {
  bot: BotItem;
  session: Session;
  lane: Lane;
  onClose: () => void;
  onDone: (said: string) => void;
}

export function BotAttachDialog({ bot, session, lane, onClose, onDone }: BotAttachDialogProps) {
  const [note, setNote] = useState('');
  const [wake, setWake] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const back = () => !busy && onClose();

  const submit = () => {
    setBusy(true);
    setError(null);
    const trimmed = note.trim();
    attachBotSession(bot.id, session.key, trimmed || null, wake).then(
      () => onDone(wake ? `Put “${session.title}” under ${bot.name}.` : `Put “${session.title}” under ${bot.name} quietly.`),
      (e: unknown) => {
        setBusy(false);
        setError(errorText(e));
      },
    );
  };

  return (
    <Dialog
      className="ca-renamedlg ca-botattach"
      title={`Put under ${bot.name}`}
      lede={`“${session.title}” (${session.account} in ${lane.callsign}) becomes a helper under ${bot.name}: its turns report to ${bot.name} as they finish. You can take it back any time with Make it my own.`}
      busy={busy}
      onClose={back}
      onSubmit={submit}
      aside={error ? <span className="ca-form-error">{error}</span> : undefined}
      foot={
        <>
          <Button variant="ghost" size="sm" disabled={busy} onClick={back}>
            Cancel
          </Button>
          <Button variant="primary" size="sm" type="submit" disabled={busy}>
            Put under bot
          </Button>
        </>
      }
    >
      <div className="ca-dialog-body ca-botattach-body">
        <label className="ca-field">
          <span>Note for {bot.name} (optional)</span>
          <input
            value={note}
            autoFocus
            disabled={busy || !wake}
            placeholder={`What should ${bot.name} do with it?`}
            onChange={(e) => setNote(e.target.value)}
          />
        </label>
        <label className="ca-check" title={`Unticked, ${bot.name} isn’t woken right now and learns of this session on its next turn end or scheduled wake.`}>
          <CheckBox checked={wake} disabled={busy} onChange={setWake} />
          <span>Tell {bot.name} now</span>
        </label>
        {!bot.may.send && (
          <p className="ca-meta">
            {bot.name} may not message sessions directly: it can still watch this session and report to you.
          </p>
        )}
      </div>
    </Dialog>
  );
}
