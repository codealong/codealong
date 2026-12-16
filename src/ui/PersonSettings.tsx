// Only an explicit reveal asks for a recovery secret. A closed panel or a
// different action drops the previous input and output, including on error.
import { useEffect, useState } from 'react';
import { personIdentity } from '../api';
import { copyText } from '../clipboard';
import { platform } from '../platform';
import type { PersonAction, PersonStatus } from '../types';
import { Button } from './primitives';

type Step = 'home' | 'transfer' | 'approve' | 'restore' | 'backup' | 'rotate' | 'reveal' | 'cloud';

function Output({label, value, privateCode}: {label: string; value: string; privateCode?: boolean}) {
  const [copied, setCopied] = useState(false);
  return <>
    <label className="ca-field"><span>{label}</span>
      <textarea rows={privateCode ? 2 : 3} readOnly autoComplete="off" spellCheck={false} value={value} onFocus={(e) => e.target.select()} />
    </label>
    {!privateCode && <Button size="sm" onClick={async () => setCopied(await copyText(value))}>{copied ? 'Copied' : 'Copy code'}</Button>}
  </>;
}

export function PersonSettings() {
  const [open, setOpen] = useState(false);
  return <div className="ca-person">
    <div className="ca-team-line">
      <strong>My identity</strong>
      <Button size="sm" aria-expanded={open} onClick={() => setOpen(!open)}>{open ? 'Close' : 'Manage identity'}</Button>
    </div>
    {open ? <IdentityPanel /> : <p>Keep your team assignments when you change computers. Restore before joining a team on a new computer.</p>}
  </div>;
}

function IdentityPanel() {
  const [person, setPerson] = useState<PersonStatus>();
  const [step, setStep] = useState<Step>('home');
  const [busy, setBusy] = useState(true);
  const [input, setInput] = useState('');
  const [output, setOutput] = useState('');
  const [note, setNote] = useState('');
  const [error, setError] = useState('');
  const uuid = person?.uuid ?? '';
  const mac = platform() === 'mac';
  useEffect(() => {
    let active = true;
    void personIdentity({kind: 'view'}).then((status) => {
      if (active) setPerson(status);
    }, (e) => { if (active) setError(String(e)); }).finally(() => { if (active) setBusy(false); });
    return () => { active = false; };
  }, []);
  useEffect(() => {
    if (step !== 'reveal' || !output) return;
    const clear = () => setOutput('');
    const timer = setTimeout(clear, 60000);
    window.addEventListener('blur', clear);
    return () => { clearTimeout(timer); window.removeEventListener('blur', clear); };
  }, [step, output]);
  function show(next: Step) {
    setStep(next);
    setInput('');
    setOutput('');
    setNote('');
    setError('');
  }
  async function run(action: PersonAction, message?: string) {
    setBusy(true);
    setError('');
    setOutput('');
    try {
      const result = await personIdentity(action);
      if (result.uuid) setPerson({...result, value: null});
      if (result.value) setOutput(result.value);
      setInput('');
      if (message) { show('home'); setNote(message); }
    } catch (e) { setError(String(e)); }
    finally { setBusy(false); }
  }
  const enter = (label: string) => <label className="ca-field"><span>{label}</span>
    <input type={step === 'restore' ? 'password' : 'text'} value={input} spellCheck={false} autoComplete="off" onChange={(e) => setInput(e.target.value)} />
  </label>;
  const pick = (id: Step, label: string) => <Button size="sm" onClick={() => show(id)}>{label}</Button>;
  const restored = 'Identity restored. Each project still requires membership.';
  return <fieldset className="ca-settings-fields" disabled={busy}>
    {uuid && <>
      <label className="ca-field"><span>Person ID · Signing key {person?.generation}</span>
        <input readOnly value={uuid} onFocus={(e) => e.target.select()} />
      </label>
      {step === 'home' && <>
        <p>Only you see this ID. Each project recognizes you by a different key. Keep a recovery code somewhere safe.</p>
        <div className="ca-team-line">{pick('reveal', 'Recovery code')}{pick('approve', 'Approve another computer')}{pick('rotate', 'Rotate key')}</div>
        {mac && <div className="ca-team-line">{pick('backup', 'Back up to iCloud Keychain')}</div>}
      </>}
    </>}
    {step === 'home' && !busy && <>
      <p>{person?.used ? 'This computer has joined teams. Only the same identity can be restored here.' : 'Already use Codealong on another computer?'}</p>
      <div className="ca-team-line">{pick('transfer', 'Use another computer')}{pick('restore', 'Restore with code')}{mac && pick('cloud', 'Restore from iCloud')}</div>
    </>}
    {step === 'transfer' && <>
      <p>On your trusted computer, open Settings › Devices › Manage identity › Approve another computer. Exchange codes directly within 10 minutes.</p>
      {!output ? <Button size="sm" onClick={() => void run({kind: 'request'})}>Create request</Button> : <>
        <Output label="Request code" value={output} />
        {enter('Approval code from your trusted computer')}
        <Button size="sm" disabled={!input.trim()} onClick={() => void run({kind: 'accept', reply: input}, restored)}>Use this identity</Button>
      </>}
    </>}
    {step === 'approve' && (!output ? <>
      <p>Only approve a computer you control. Compare the full request on both screens. This gives the other computer your identity and recovery secret.</p>
      {enter('Request code from the new computer')}
      <Button size="sm" disabled={!input.trim()} onClick={() => void run({kind: 'approve', request: input, uuid})}>Approve this computer</Button>
    </> : <Output label="Approval code for the new computer" value={output} />)}
    {step === 'reveal' && <>
      <p>Anyone with this code can act as you. Save it in a password manager. It hides after a minute or when you leave this window.</p>
      {output ? <Output privateCode label="Private recovery code" value={output} /> :
        <Button size="sm" onClick={() => void run({kind: 'reveal', uuid})}>Reveal recovery code</Button>}
    </>}
    {step === 'rotate' && <>
      <p>Replace this computer’s identity signing key on the next sync. Your ID and recovery code stay the same. Remove lost devices from each team separately.</p>
      <Button size="sm" onClick={() => void run({kind: 'rotate', uuid}, 'Signing key rotated.')}>Rotate signing key</Button>
    </>}
    {step === 'backup' && <>
      <p>Save your recovery secret in iCloud Keychain. Keep your person ID to find it. Check that iCloud Keychain sync is enabled on both Macs.</p>
      <Button size="sm" onClick={() => void run({kind: 'backup', uuid}, 'Backup saved in the local iCloud Keychain. Apple manages sync.')}>Save backup</Button>
    </>}
    {(step === 'restore' || step === 'cloud') && <>
      <p>Restoring replaces an unused local identity. It does not grant access to projects.</p>
      {enter(step === 'cloud' ? 'Person ID from your backup' : 'Private recovery code')}
      <Button size="sm" disabled={!input.trim()} onClick={() => void run(step === 'cloud' ? {kind: 'cloud', uuid: input} : {kind: 'restore', code: input}, restored)}>Restore identity</Button>
    </>}
    {error && <p role="alert">{error}</p>}
    {note && <p role="status">{note}</p>}
    {step !== 'home' && <Button size="sm" variant="ghost" onClick={() => show('home')}>Back to identity</Button>}
  </fieldset>;
}
