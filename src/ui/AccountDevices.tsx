// Settings › Accounts' view of your other Macs (deviceAccounts.ts): on each account's card, how the
// same subscription stands on each of them, with Sign in where it wants signing in there (which
// that Mac does, with you at the provider's page here: SignInElsewhere.tsx), and under the cards,
// the accounts only they have, each with Add here, which opens the new-account form for it. Each
// Mac signs in for itself.

import { useState } from 'react';
import { HARNESS_WORD, SIGNS_IN_ELSEWHERE } from '../harness';
import { type AccountKey, type Elsewhere, elsewhereNote, onlyElsewhere, onMacs, signedInWords, thereWords } from '../deviceAccounts';
import type { DeviceView, Usage } from '../types';
import { DeviceBadge } from './DeviceBadge';
import { Button, cx } from './primitives';
import { SignInElsewhere } from './SignInElsewhere';

/** Why an account can't be signed in on `device` from here, when it can't. */
export function signInBlocked(device: Pick<DeviceView, 'name' | 'online' | 'remoteControl'>): string | null {
  if (!device.online) return `${device.name} is away.`;
  if (!device.remoteControl) return `${device.name} doesn’t let its linked devices act there: turn on “Let my linked devices act on sessions here” in its Settings › Devices.`;
  return null;
}

/** An account card's Devices line, for the card's `ca-kv` list: nothing without other Macs. */
export function AccountOnMacs({ mine, macs, now }: { mine: AccountKey; macs: DeviceView[]; now: number }) {
  const [signing, setSigning] = useState<{ device: DeviceView; account: string } | null>(null);
  if (macs.length === 0) return null;
  return (
    <>
      <dt>Devices</dt>
      <dd className="ca-acct-macs">
        {onMacs(mine, macs).map(({ device, account }) => {
          const { words, ok } = thereWords(mine.account, account);
          const who = account && account.account !== mine.account ? signedInWords(account) : null;
          const blocked = signInBlocked(device);
          return (
            <span key={device.key} className="ca-acct-mac" title={who ?? undefined}>
              <DeviceBadge device={device} now={now} plain />
              <span className={cx('ca-acct-mac-state', ok === false && 'is-attn', ok === null && 'is-none')}>{words}</span>
              {account && ok === false && SIGNS_IN_ELSEWHERE.includes(account.harness) && (
                <Button variant="ghost" size="sm" className="ca-acct-mac-signin" disabled={!!blocked} title={blocked ?? `Signs ${account.account} in on ${device.name}: you sign in on the provider’s page here`} onClick={() => setSigning({ device, account: account.account })}>
                  Sign in…
                </Button>
              )}
            </span>
          );
        })}
      </dd>
      {signing && <SignInElsewhere device={signing.device} account={signing.account} harness={mine.harness} onClose={() => setSigning(null)} />}
    </>
  );
}

/** Under the cards: the accounts your other Macs have and this one hasn't. */
export function OnOtherMacs({ here, macs, now, busy, onAdd }: { here: AccountKey[]; macs: DeviceView[]; now: number; busy: boolean; onAdd: (account: Usage) => void }) {
  const elsewhere = onlyElsewhere(here, macs);
  if (elsewhere.length === 0) return null;
  return (
    <section className="ca-found" aria-labelledby="ca-elsewhere-title">
      <h4 className="ca-label" id="ca-elsewhere-title">
        On your other devices
      </h4>
      <div className="ca-found-list">
        {elsewhere.map((e) => (
          <ElsewhereRow key={`${e.macs[0].key}/${e.account.account}`} e={e} now={now} busy={busy} onAdd={onAdd} />
        ))}
      </div>
    </section>
  );
}

function ElsewhereRow({ e, now, busy, onAdd }: { e: Elsewhere; now: number; busy: boolean; onAdd: (account: Usage) => void }) {
  const { account } = e;
  return (
    <div className="ca-found-row">
      <div className="ca-found-main">
        <div className="ca-found-title">
          <span className="ca-ucard-name">{account.account}</span>
          <span className="ca-ucard-plan">{[HARNESS_WORD[account.harness], account.plan].filter(Boolean).join(' · ')}</span>
          <span className="ca-acct-elsewhere-macs">
            {e.macs.map((m) => (
              <DeviceBadge key={m.key} device={m} now={now} plain />
            ))}
          </span>
        </div>
        <p className="ca-found-note">{elsewhereNote(account)}</p>
      </div>
      <Button size="sm" icon="plus" disabled={busy} title="Opens the form for a new account by its name; then sign it in on this Mac" onClick={() => onAdd(account)}>
        Add here
      </Button>
    </div>
  );
}
