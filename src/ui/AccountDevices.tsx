// Settings › Accounts' view of your other Macs (deviceAccounts.ts): on each account's card, how the
// same subscription stands on each of them, and under the cards, the accounts only they have, each
// with Add here, which opens the new-account form for it. Each Mac signs in for itself.

import { HARNESS_WORD } from '../harness';
import { type AccountKey, type Elsewhere, onlyElsewhere, onMacs, signedInWords, thereWords } from '../deviceAccounts';
import type { DeviceView, Usage } from '../types';
import { DeviceBadge } from './DeviceBadge';
import { Button, cx } from './primitives';

/** An account card's Devices line, for the card's `ca-kv` list: nothing without other Macs. */
export function AccountOnMacs({ mine, macs, now }: { mine: AccountKey; macs: DeviceView[]; now: number }) {
  if (macs.length === 0) return null;
  return (
    <>
      <dt>Devices</dt>
      <dd className="ca-acct-macs">
        {onMacs(mine, macs).map(({ device, account }) => {
          const { words, ok } = thereWords(mine.account, account);
          const who = account && account.account !== mine.account ? signedInWords(account) : null;
          return (
            <span key={device.key} className="ca-acct-mac" title={who ?? undefined}>
              <DeviceBadge device={device} now={now} />
              <span className={cx('ca-acct-mac-state', ok === false && 'is-attn', ok === null && 'is-none')}>{words}</span>
            </span>
          );
        })}
      </dd>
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
  const who = signedInWords(account);
  return (
    <div className="ca-found-row">
      <div className="ca-found-main">
        <div className="ca-found-title">
          <span className="ca-ucard-name">{account.account}</span>
          <span className="ca-ucard-plan">{[HARNESS_WORD[account.harness], account.plan].filter(Boolean).join(' · ')}</span>
          <span className="ca-acct-elsewhere-macs">
            {e.macs.map((m) => (
              <DeviceBadge key={m.key} device={m} now={now} />
            ))}
          </span>
        </div>
        <p className="ca-found-note">{who ? `Signed in as ${who}. This Mac signs in to it separately.` : 'This Mac signs in to it separately.'}</p>
      </div>
      <Button size="sm" icon="plus" disabled={busy} title="Opens the form for a new account by its name; then sign it in on this Mac" onClick={() => onAdd(account)}>
        Add here
      </Button>
    </div>
  );
}
