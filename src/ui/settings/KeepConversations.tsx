// Settings › Automation › Delete old conversations: how long each account's stay on this machine
// after they were last active (`[sessions] keep_conversations`, `keep_conversations_for`,
// retention.rs). Days shorter than you agreed to for an account delete for good, so what goes is
// shown first and saved on your Delete, which is what agrees to it; longer ones, or Never, save as
// picked. The server says which (`keep_conversations`), as config.toml may have days you never
// agreed to (an agent's, or your own by hand): those wait, with a button here that shows them.

import { useEffect, useState } from 'react';
import { daysNotAgreed, keepConversations, retentionPlan } from '../../api';
import { sizeWords } from '../../filePreview';
import { DELETES, HARNESS_WORD } from '../../harness';
import { errorText } from '../../report';
import { count } from '../../format';
import type { AccountCfg, AccountPlan, Config } from '../../types';
import { Button, Dialog, Seg, Select } from '../primitives';

export interface Keeps {
  days: number;
  own: Record<string, number>;
}

const DAYS: { id: number; label: string }[] = [
  { id: 0, label: 'Never' },
  { id: 14, label: 'After 2 weeks' },
  { id: 30, label: 'After 30 days' },
  { id: 90, label: 'After 90 days' },
  { id: 365, label: 'After a year' },
];

/** The choices, with the file's own days among them when it says others. */
export function keepOptions(current: number): { id: number; label: string }[] {
  if (DAYS.some((o) => o.id === current)) return DAYS;
  return [...DAYS, { id: current, label: `After ${current} days` }].sort((a, b) => a.id - b.id);
}

const LISTED = new Intl.ListFormat('en-GB');

/** What becomes of one account's conversations, as its line in the dialog says it. */
export function planWords(p: AccountPlan): string {
  if (p.days == null) return 'Not changed';
  if (p.problem) return `Couldn’t be counted: ${p.problem}`;
  const goes = p.goes === 0 ? 'Nothing that old now' : `${count(p.goes, 'conversation').replace(/^\d+/, (n) => Number(n).toLocaleString('en-US'))}, ${sizeWords(p.bytes)}`;
  const stays = p.stays > 0 ? `; ${p.stays.toLocaleString('en-US')} in use or pinned stay` : '';
  return `${goes}${stays}`;
}

export function KeepConversationsField({ cfg, disabled, onReload }: { cfg: Config; disabled: boolean; onReload: () => void }) {
  // Older preview config.json snapshots may omit `sessions` or its keys.
  const now: Keeps = { days: cfg.sessions?.keep_conversations ?? 0, own: cfg.sessions?.keep_conversations_for ?? {} };
  const accounts: AccountCfg[] = cfg.accounts ?? [];
  // The rest keep theirs whatever the days (retention.rs `How::Never`).
  const goes = accounts.filter((a) => DELETES.includes(a.harness));
  const [asking, setAsking] = useState<Keeps | null>(null);
  const [saves, setSaves] = useState(0);
  const [each, setEach] = useState(Object.keys(now.own).length > 0);
  const [error, setError] = useState<string | null>(null);
  // The accounts whose days in the file wait for you to be shown what they delete.
  const [waiting, setWaiting] = useState<string[]>([]);
  const said = JSON.stringify([now, accounts.map((a) => a.name)]);
  useEffect(() => {
    let gone = false;
    daysNotAgreed(now.days, now.own).then(
      (w) => !gone && setWaiting(w),
      (e: unknown) => !gone && setError(errorText(e)),
    );
    return () => {
      gone = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- `said` is what `now` and the accounts come to, made again on every render; `saves` counts yours, after which none may wait
  }, [said, saves]);
  /** The accounts still to be shown, when nothing was saved. */
  const save = async (next: Keeps, shown?: Record<string, number>): Promise<string[]> => {
    const toShow = await keepConversations(next.days, next.own, shown);
    if (toShow.length === 0) {
      setAsking(null);
      setSaves((n) => n + 1);
      onReload();
    }
    return toShow;
  };
  const pick = (next: Keeps) => {
    setError(null);
    save(next).then(
      (toShow) => toShow.length > 0 && setAsking(next),
      (e: unknown) => setError(errorText(e)),
    );
  };
  const pickOwn = (account: string, days: number | null) => {
    const own = { ...now.own };
    if (days == null) delete own[account];
    else own[account] = days;
    pick({ ...now, own });
  };
  const everyones = keepOptions(now.days).find((o) => o.id === now.days)!.label;
  return (
    <fieldset className="ca-settings-fields" disabled={disabled}>
      <div className="ca-field">
        <span>Delete old conversations</span>
        <Seg className="ca-settings-theme" label="Delete old conversations" options={keepOptions(now.days)} value={now.days} onPick={(id) => id !== now.days && pick({ ...now, days: id })} />
        <small>
          How long a conversation stays on this machine after you or its agent last wrote in it. Then it’s deleted for good, from its agent’s own app or command line too. Never leaves it to each agent: Claude Code deletes a terminal session’s after 30 days, and Codex keeps them. What you’ve pinned or snoozed stays, as does anything running, except in Claude Code, which goes by age alone. Claude Code and Codex accounts, for now: sessions of the Claude app and other agents aren’t deleted, nor are copies in a transcript archive.
        </small>
        {waiting.length > 0 && (
          <div className="ca-keep-waiting" role="status">
            <span>The days config.toml has for {LISTED.format(waiting)} wait for your OK: they delete nothing until you’ve seen what would go.</span>
            <Button variant="ghost" size="sm" onClick={() => setAsking(now)}>
              Show what would go…
            </Button>
          </div>
        )}
        {error && <span className="ca-form-error">{error}</span>}
        {each ? (
          <div className="ca-keep-accounts">
            {goes.map((a) => (
              <div key={a.name}>
                <span>{a.name}</span>
                <Select
                  label={`Delete ${a.name}’s old conversations`}
                  value={a.name in now.own ? String(now.own[a.name]) : ''}
                  options={[{ id: '', label: `As above: ${everyones.toLowerCase()}` }, ...keepOptions(now.own[a.name] ?? 0).map((o) => ({ id: String(o.id), label: o.label }))]}
                  onPick={(v) => pickOwn(a.name, v === '' ? null : Number(v))}
                />
              </div>
            ))}
          </div>
        ) : (
          <Button variant="ghost" size="sm" className="ca-keep-each" onClick={() => setEach(true)}>
            Set by account…
          </Button>
        )}
      </div>
      {asking && <KeepDialog next={asking} accounts={accounts} onClose={() => setAsking(null)} onSave={(shown) => save(asking, shown)} />}
    </fieldset>
  );
}

function KeepDialog({ next, accounts, onClose, onSave }: { next: Keeps; accounts: AccountCfg[]; onClose: () => void; onSave: (shown: Record<string, number>) => Promise<string[]> }) {
  const [plan, setPlan] = useState<AccountPlan[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let gone = false;
    retentionPlan(next.days, next.own).then(
      (p) => !gone && setPlan(p),
      (e: unknown) => !gone && setError(errorText(e)),
    );
    return () => {
      gone = true;
    };
  }, [next]);
  const kept = [...new Set(accounts.filter((a) => !DELETES.includes(a.harness)).map((a) => HARNESS_WORD[a.harness]))];
  const submit = () => {
    if (!plan) return;
    setBusy(true);
    setError(null);
    const shown = Object.fromEntries(plan.flatMap((p) => (p.how !== 'never' && p.days != null ? [[p.account, p.days]] : [])));
    onSave(shown)
      .then((toShow) => {
        // An account added since the plan was made. Saved, the dialog has closed.
        if (toShow.length > 0) throw new Error(`Nothing was saved: this doesn’t show ${LISTED.format(toShow)}. Close it and pick the days again.`);
      })
      .catch((e: unknown) => {
        setBusy(false);
        setError(errorText(e));
      });
  };
  return (
    <Dialog
      className="ca-renamedlg ca-keepdlg"
      title="Delete old conversations?"
      lede="They’re deleted for good, with no Undo. It starts within the hour and goes on a few hundred at a time, so you can still turn it off."
      busy={busy}
      onClose={onClose}
      onSubmit={submit}
      aside={error ? <span className="ca-form-error">{error}</span> : undefined}
      foot={
        <>
          <Button variant="ghost" size="sm" disabled={busy} onClick={onClose} autoFocus>
            Cancel
          </Button>
          <Button variant="primary" size="sm" type="submit" disabled={busy || !plan}>
            Delete old conversations
          </Button>
        </>
      }
    >
      <div className="ca-dialog-body">
        <dl className="ca-keep-plan">
          {!plan && !error && <dt>Counting…</dt>}
          {plan?.filter((p) => p.how !== 'never').map((p) => (
            <div key={p.account}>
              <dt>
                {p.account}
                {p.days != null && <small>{keepOptions(p.days).find((o) => o.id === p.days)!.label.toLowerCase()}</small>}
              </dt>
              <dd>{planWords(p)}</dd>
            </div>
          ))}
        </dl>
        {kept.length > 0 && <p className="ca-keep-kept">{LISTED.format(kept)} conversations aren’t deleted.</p>}
      </div>
    </Dialog>
  );
}
