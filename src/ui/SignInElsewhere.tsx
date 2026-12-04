// Signing one of your accounts in on another Mac, from here (Settings › Accounts' Devices line):
// that Mac runs the account's own sign-in, out of sight (signinrun.rs), and this dialog shows what
// it printed for a browser anywhere: the provider's page, which opens in your browser here, and a
// code to enter there or a box for the one the page gives, which goes back to that Mac. The
// sign-in is made and kept there; nothing of it is kept here. It asks how the sign-in stands every
// couple of seconds while it waits, and stops one you close before it's done.

import { useEffect, useState } from 'react';
import { deviceSignIn, deviceSignInCancel, deviceSignInCode, deviceSignInState, openUrl } from '../api';
import { HARNESS_WORD } from '../harness';
import { useLatest } from '../latest';
import type { DeviceView, Harness, SignInRun } from '../types';
import { Button, Dialog } from './primitives';

/** How often a sign-in that's waiting is asked how it stands. */
const EVERY_MS = 2000;

interface SignInElsewhereProps {
  device: Pick<DeviceView, 'short' | 'name'>;
  account: string;
  harness: Harness;
  onClose: () => void;
}

const said = (e: unknown) => String(e).replace(/^Error: /, '');

export function SignInElsewhere({ device, account, harness, onClose }: SignInElsewhereProps) {
  const [run, setRun] = useState<SignInRun | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [code, setCode] = useState('');
  const [busy, setBusy] = useState(false);
  // Counts the starts, so Try again starts afresh.
  const [tries, setTries] = useState(0);
  const mac = device.short;

  useEffect(() => {
    let over = false;
    setRun(null);
    setError(null);
    setCode('');
    deviceSignIn(mac, account).then(
      (r) => !over && setRun(r),
      (e: unknown) => !over && setError(said(e)),
    );
    return () => {
      over = true;
    };
  }, [mac, account, tries]);

  const id = run?.id;
  const state = run?.state;
  useEffect(() => {
    if (!id || state === 'done' || state === 'failed') return;
    const timer = setInterval(() => {
      deviceSignInState(mac, id).then(setRun, (e: unknown) => setError(said(e)));
    }, EVERY_MS);
    return () => clearInterval(timer);
  }, [mac, id, state]);

  // One closed before it's done is stopped there, rather than left waiting for a code.
  const latest = useLatest(run);
  useEffect(
    () => () => {
      const r = latest.current;
      // A sign-in that's gone already, or a Mac that's gone away, has nothing left to stop.
      if (r && r.state !== 'done' && r.state !== 'failed') deviceSignInCancel(mac, r.id).catch(() => {});
    },
    [mac, latest],
  );

  const send = async () => {
    if (!run || !code.trim()) return;
    setBusy(true);
    setError(null);
    try {
      setRun(await deviceSignInCode(mac, run.id, code));
    } catch (e) {
      setError(said(e));
    } finally {
      setBusy(false);
    }
  };

  const pasting = run?.state === 'waiting' && run.paste;
  const ended = !!error || run?.state === 'failed';
  return (
    <Dialog
      className="ca-signin"
      title={`Sign in ${account} on ${device.name}`}
      lede={`${device.name} runs ${HARNESS_WORD[harness]}’s own sign-in. You sign in on the provider’s page in your browser here, and the sign-in is made and kept on ${device.name}.`}
      busy={busy}
      onClose={onClose}
      onSubmit={pasting ? () => void send() : undefined}
      foot={
        run?.state === 'done' ? (
          <Button variant="primary" size="sm" onClick={onClose}>
            Done
          </Button>
        ) : (
          <>
            <Button variant="ghost" size="sm" onClick={onClose}>
              {ended ? 'Close' : 'Cancel'}
            </Button>
            {ended && (
              <Button variant="primary" size="sm" onClick={() => setTries((n) => n + 1)}>
                Try again
              </Button>
            )}
            {pasting && (
              <Button variant="primary" size="sm" type="submit" disabled={busy || !code.trim()}>
                Sign in
              </Button>
            )}
          </>
        )
      }
    >
      <div className="ca-dialog-body ca-signin-body">
        <SignInSteps run={run} error={error} device={device.name} account={account} code={code} onCode={setCode} onError={(e) => setError(said(e))} />
      </div>
    </Dialog>
  );
}

interface StepsProps {
  run: SignInRun | null;
  error: string | null;
  device: string;
  account: string;
  code: string;
  onCode: (code: string) => void;
  onError: (e: unknown) => void;
}

function SignInSteps({ run, error, device, account, code, onCode, onError }: StepsProps) {
  if (error) return <p className="ca-form-error">{error}</p>;
  if (!run || run.state === 'starting') return <p className="ca-signin-note">Waiting for {device} to give its sign-in page…</p>;
  if (run.state === 'signing-in') return <p className="ca-signin-note">Signing in on {device}…</p>;
  if (run.state === 'done') return <p className="ca-signin-note">{account} is signed in on {device}.</p>;
  if (run.state === 'failed') return <p className="ca-form-error">{run.said ?? 'The sign-in ended before it was done.'}</p>;
  return (
    <ol className="ca-signin-steps">
      <li>
        <Button size="sm" icon="external" onClick={() => void openUrl(run.url).catch(onError)}>
          Open the sign-in page
        </Button>
        <span className="ca-signin-url" title={run.url}>
          {run.url}
        </span>
      </li>
      {run.code && (
        <li>
          <span>Enter this code there:</span>
          <code className="ca-signin-code">{run.code}</code>
          <span className="ca-signin-note">{device} signs in by itself once you have.</span>
        </li>
      )}
      {run.paste && (
        <li>
          <label className="ca-field">
            <span>Paste the code the page gives you</span>
            <input value={code} autoFocus spellCheck={false} autoCapitalize="off" autoCorrect="off" onChange={(e) => onCode(e.target.value)} />
          </label>
          {run.said && <p className="ca-form-error">{run.said}</p>}
        </li>
      )}
    </ol>
  );
}
