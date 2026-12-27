// Puts an existing session under a bot as its helper (calls.rs `attach_bot_session`): opened from
// a session's menu (`Put under bot`) or by dragging a session row onto a bot's face or row in
// Sessions. Optionally includes a short handoff note and wakes the bot now; unticking Wake attaches
// quietly so the bot learns of it on its next turn end or scheduled wake. When the session runs
// inside a boundary that keeps it from the bot, explains that it stays inside by default and offers
// an explicit user-only override for non-sensitive sessions.

import { useEffect, useState } from 'react';
import { attachBotSession, botBoundaryCheck } from '../api';
import { boundaryWords } from '../boundary';
import { errorText } from '../report';
import type { BotItem, Lane, Session } from '../types';
import { Button, CheckBox, cx, Dialog, Icon } from './primitives';

interface BotAttachDialogProps {
  bot: BotItem;
  session: Session;
  lane: Lane;
  onClose: () => void;
  onDone: (said: string) => void;
}

function attachDoneWords(title: string, botName: string, wake: boolean, boundaries: readonly string[], allowBoundary: boolean): string {
  const base = wake ? `Put “${title}” under ${botName}` : `Put “${title}” under ${botName} quietly`;
  if (boundaries.length === 0) return `${base}.`;
  const names = boundaries.join(', ');
  return allowBoundary ? `${base} (allowed across ${names}).` : `${base} (kept in ${names}).`;
}

export function BotAttachDialog({ bot, session, lane, onClose, onDone }: BotAttachDialogProps) {
  const [note, setNote] = useState('');
  const [wake, setWake] = useState(true);
  const [boundaries, setBoundaries] = useState<string[]>([]);
  const [allowBoundary, setAllowBoundary] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const back = () => !busy && onClose();

  useEffect(() => {
    let live = true;
    setBoundaries([]);
    setAllowBoundary(false);
    botBoundaryCheck(bot.id, session.key, null).then(
      (res) => {
        if (live) setBoundaries(res?.boundaries ?? []);
      },
      // Preflight is advisory; the server re-evaluates boundaries on submit.
      () => {},
    );
    return () => {
      live = false;
    };
  }, [bot.id, session.key]);

  const submit = () => {
    setBusy(true);
    setError(null);
    const trimmed = note.trim();
    const override = allowBoundary && boundaries.length > 0;
    const req = override
      ? attachBotSession(bot.id, session.key, trimmed || null, wake, true)
      : attachBotSession(bot.id, session.key, trimmed || null, wake);
    req.then(
      () => onDone(attachDoneWords(session.title, bot.name, wake, boundaries, override)),
      (e: unknown) => {
        setBusy(false);
        setError(errorText(e));
      },
    );
  };

  const boundaryNames = boundaries.join(', ');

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
        {boundaries.length > 0 && (
          <div className={cx('ca-botattach-boundary', allowBoundary && 'is-allowed')}>
            <div className="ca-botattach-boundary-head">
              <Icon name={allowBoundary ? 'shield-off' : 'shield'} size={14} />
              <span>
                {boundaries.length === 1 ? 'Boundary' : 'Boundaries'}: {boundaryNames}
              </span>
            </div>
            <p className="ca-botattach-boundary-copy">
              {session.account} is in {boundaryWords(boundaries)}, which {bot.name} isn’t in. By default, {bot.name} gets turn-end notices and asks you before reading what this session said.
            </p>
            <label className="ca-check">
              <CheckBox checked={allowBoundary} disabled={busy} onChange={setAllowBoundary} />
              <span>
                Let {bot.name} read this session across {boundaryNames}
              </span>
            </label>
            <p className="ca-meta">
              For non-sensitive sessions: {bot.name} (and its future sessions while attached) can read it and receive its messages without asking.
            </p>
          </div>
        )}
        {!bot.may.send && (
          <p className="ca-meta">
            {bot.name} may not message sessions directly: it can still watch this session and report to you.
          </p>
        )}
      </div>
    </Dialog>
  );
}
