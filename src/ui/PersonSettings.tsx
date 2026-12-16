// Only an explicit reveal asks for a recovery secret. A closed panel or a
// different action drops the previous input and output, including on error.
import { useEffect, useState } from 'react';
import { personIdentity, personVault } from '../api';
import { copyText } from '../clipboard';
import { platform } from '../platform';
import type { PersonAction, PersonStatus, VaultAccount, VaultAction } from '../types';
import { ProfileSelect } from './ProfileSelect';
import { Button } from './primitives';

type Step = 'home' | 'transfer' | 'approve' | 'restore' | 'rotate' | 'reveal' | 'vault';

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
      </>}
    </>}
    {step === 'home' && !busy && <>
      {pick('vault', '1Password backup')}
      <p>{person?.used ? 'Leave your independent teams before switching to a different identity.' : 'Already use Codealong on another computer?'}</p>
      <div className="ca-team-line">{pick('transfer', 'Use another computer')}{pick('restore', 'Restore with code')}</div>
    </>}
    {step === 'vault' && <VaultPanel uuid={uuid} used={!!person?.used} onBusy={setBusy} onRestore={(result) => {
      setPerson(result);
      show('home');
      setNote(restored);
    }} />}
    {step === 'transfer' && <>
      <p>On your trusted computer, open Settings › Devices › Manage identity › Approve another computer. Exchange codes directly within 10 minutes. This replaces your local identity, so save its recovery code first.</p>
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
      {mac && <p>For iCloud backup, add a private entry in Apple Passwords. Use “Codealong recovery” as the title, your person ID as the user name and this code as the password. Enable iCloud Passwords &amp; Keychain to sync it.</p>}
      <p>Anyone with this code can act as you. Save it in a password manager. It hides after a minute or when you leave this window.</p>
      {output ? <Output privateCode label="Private recovery code" value={output} /> :
        <Button size="sm" onClick={() => void run({kind: 'reveal', uuid})}>Reveal recovery code</Button>}
    </>}
    {step === 'rotate' && <>
      <p>Replace this computer’s identity signing key on the next sync. Your ID and recovery code stay the same. Remove lost devices from each team separately.</p>
      <Button size="sm" onClick={() => void run({kind: 'rotate', uuid}, 'Signing key rotated.')}>Rotate signing key</Button>
    </>}
    {step === 'restore' && <>
      <p>Restoring replaces the local identity. Save your existing recovery code first. Team access stays separate.</p>
      {mac && <p>If you saved a backup in Apple Passwords, find “Codealong recovery” and paste its password here.</p>}
      {enter('Private recovery code')}
      <Button size="sm" disabled={!input.trim()} onClick={() => void run({kind: 'restore', code: input}, restored)}>Restore identity</Button>
    </>}
    {error && <p role="alert">{error}</p>}
    {note && <p role="status">{note}</p>}
    {step !== 'home' && <Button size="sm" variant="ghost" onClick={() => show('home')}>Back to identity</Button>}
  </fieldset>;
}

// Account discovery only runs on an explicit visit. Switching accounts drops
// the previous result, including any pending choice of identity to restore.
function VaultPanel({uuid, used, onBusy, onRestore}: {
  uuid: string; used: boolean; onBusy: (busy: boolean) => void; onRestore: (result: PersonStatus) => void;
}) {
  const [accounts, setAccounts] = useState<VaultAccount[]>([]);
  const [account, setAccount] = useState('');
  const [identities, setIdentities] = useState<string[]>([]);
  const [target, setTarget] = useState('');
  const [note, setNote] = useState('');
  const [error, setError] = useState('');
  const [waiting, setWaiting] = useState(false);
  function choose(id: string) {
    setAccount(id);
    setTarget('');
    setIdentities([]);
    setNote('');
    setError('');
  }
  async function request(action: VaultAction) {
    onBusy(true);
    setWaiting(true);
    setError('');
    setNote('');
    try {
      const reply = await personVault(action);
      switch (reply.kind) {
        case 'accounts':
          setAccounts(reply.accounts);
          choose(reply.accounts.length === 1 ? reply.accounts[0].id : '');
          break;
        case 'found':
          setIdentities(reply.identities);
          setTarget(reply.identities.length === 1 ? reply.identities[0] : '');
          if (!reply.identities.length) setNote('No Codealong backups found in this account.');
          break;
        case 'saved': setNote('Identity backed up and verified in 1Password.'); break;
        case 'verified': setNote('Verified. The saved recovery code matches your identity.'); break;
        case 'restored': onRestore(reply.person); break;
      }
    } catch (e) { setError(String(e)); }
    finally { setWaiting(false); onBusy(false); }
  }
  const blocked = used && target && target !== uuid;
  return <>
    <strong>1Password backup</strong>
    {!accounts.length ? <>
      <p>Use the 1Password desktop app and CLI to save or restore your identity. Your projects and messages stay separate.</p>
      <Button size="sm" onClick={() => void request({kind: 'accounts'})}>Connect to 1Password</Button>
    </> : <>
      <label className="ca-field"><span>1Password account</span>
        <ProfileSelect value={account} onChange={choose} profiles={[
          ...(accounts.length > 1 ? [{id: '', name: 'Choose an account'}] : []),
          ...accounts.map(a => ({id: a.id, name: a.email + ' · ' + a.url})),
        ]} />
      </label>
      {!identities.length ? <>
        <p>Use a personal account you control. Codealong saves your recovery code in the account’s built-in private vault. Anyone with the code can act as you.</p>
        <div className="ca-team-line">
          {uuid && <Button size="sm" disabled={!account} onClick={() => void request({kind: 'backup', account, uuid})}>Back up to 1Password</Button>}
          {uuid && <Button size="sm" disabled={!account} onClick={() => void request({kind: 'verify', account, uuid})}>Verify backup</Button>}
          <Button size="sm" disabled={!account} onClick={() => void request({kind: 'find', account})}>Restore from 1Password</Button>
        </div>
      </> : <>
        <label className="ca-field"><span>Person ID to restore</span>
          <ProfileSelect value={target} onChange={(id) => {setTarget(id); setError('');}} profiles={[
            ...(identities.length > 1 ? [{id: '', name: 'Choose an identity'}] : []),
            ...identities.map(id => ({id, name: id})),
          ]} />
        </label>
        <p>{blocked ? 'Leave this computer’s independent teams before switching identities.' :
          'Confirm the person ID above. This replaces the local identity. Save your current recovery code first. Team membership stays separate.'}</p>
        <div className="ca-team-line">
          <Button size="sm" disabled={!target || !!blocked} onClick={() => void request({kind: 'restore', account, uuid: target, current: uuid})}>Restore identity</Button>
          <Button size="sm" variant="ghost" onClick={() => choose(account)}>Cancel</Button>
        </div>
      </>}
    </>}
    {waiting && <p role="status">Waiting for 1Password…</p>}
    {note && <p role="status">{note}</p>}
    {error && <p role="alert">{error}</p>}
  </>;
}
