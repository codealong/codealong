// The limit resets an account holds, in its card in the usage bar (StatusBar.tsx): how many and when
// they run out, with Use a reset once a limit is close, which asks again in the card since it
// spends one. For one that expires within a day, when Codealong uses it so it isn't lost
// (expiring.rs), with Use it now and Let it expire; and one it used by itself, for a day after.
// The card opens by itself once for each of those two (`useResetNews`) and stays until it's
// answered or closed: it's a question, and it can come up under whatever else you're doing, so a
// press elsewhere doesn't take it away unread.

import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from 'react';
import { earlyNote, expiresSoon, expiringNote, expiringTitle, heldNote, LATER_NOTE, resetNews, resetsTitle, usable, USED_TITLE, usedNote } from '../resets';
import { strings, useStored } from '../stored';
import type { Meter, ResetCredit, Resets, Usage } from '../types';
import { Button, Icon } from './primitives';
import { useDismiss } from './useDismiss';

type Used = NonNullable<Resets['used']>;

/** How long after a card asks before a click spends a reset: longer than a double-click. The card
 *  asks from when Use a reset… was pressed, or for one about to expire, from when it showed, as it
 *  can come up under the pointer by itself. */
const CONFIRM_AFTER_MS = 500;

interface AccountResetsProps {
  usage: Usage;
  now: number;
  resets?: Resets;
  /** It's close to a limit, or one is about to expire (`offered`): it offers to use one, and until
   *  then says it will. */
  offers: boolean;
  /** One Codealong used by itself within the day. */
  used?: Used;
  onUse?: (account: string, credit?: string) => void;
  onLetExpire?: (account: string, credit: string) => void;
}

/** What the card says of the account's resets, if anything. */
export function AccountResets({ usage: u, now, resets: r, offers, used, onUse, onLetExpire }: AccountResetsProps) {
  const soon = expiresSoon(r, now);
  return (
    <>
      {used && <UsedReset account={u.account} used={used} now={now} />}
      {r && soon && <ExpiringReset resets={r} credit={soon} meters={u.meters} now={now} onUse={() => onUse?.(r.account, soon.id)} onLetExpire={() => onLetExpire?.(r.account, soon.id)} />}
      {r && !soon && <HeldResets resets={r} meters={u.meters} now={now} offers={offers} onUse={onUse} />}
    </>
  );
}

/** What of them the card's label names, for a screen reader. */
export function resetsLabel(r: Resets | undefined, used: Used | undefined, now: number): string {
  const soon = expiresSoon(r, now);
  return [used && USED_TITLE, r && (soon ? expiringTitle(r, soon, now) : resetsTitle(r))].filter(Boolean).join(', ');
}

function HeldResets({ resets: r, meters, now, offers, onUse }: { resets: Resets; meters: Meter[]; now: number; offers: boolean; onUse?: (account: string, credit?: string) => void }) {
  // Use a reset asks again in the card before it spends one: the reset it showed (none when only
  // a count is known), and when it asked, so the click that asked can't also answer. The card is
  // keyed by its account, so another chip's card never opens asking.
  const [asking, setAsking] = useState<{ credit: string | undefined; at: number } | null>(null);
  const shown = r.credits[0]?.id;
  // What it offers changed (the one it asked about was used elsewhere or expired, or the count
  // moved, which is all a provider that names none says): it asks again from the start, then and
  // for any offer after.
  const offer = `${shown ?? ''}\n${r.available}`;
  useEffect(() => setAsking(null), [offer]);
  const stillAsking = asking && asking.credit === shown ? asking : null;
  const early = earlyNote(meters);
  return (
    <div className="ca-resets">
      <div className="ca-resets-title">
        <Icon name="history" size={14} stroke={2} />
        <span>{resetsTitle(r)}</span>
      </div>
      <div className="ca-resets-text" title={r.credits[0]?.description ?? undefined}>
        {heldNote(r, now)}
      </div>
      {!usable(r) ? (
        r.note && <div className="ca-resets-early">{r.note.replace(/`/g, '')}</div>
      ) : !offers ? (
        <div className="ca-resets-early">{LATER_NOTE}</div>
      ) : stillAsking ? (
        // Cancel is where Use a reset… was, so a second click there spends nothing.
        <div className="ca-resets-foot">
          <span className="ca-resets-ask">Reset {r.account}’s limits now? This uses one.</span>
          <Button
            size="sm"
            variant="primary"
            onClick={() => {
              if (performance.now() - stillAsking.at >= CONFIRM_AFTER_MS) onUse?.(r.account, stillAsking.credit);
            }}
          >
            Use a reset
          </Button>
          <Button size="sm" variant="secondary" onClick={() => setAsking(null)}>
            Cancel
          </Button>
        </div>
      ) : (
        <>
          {early && <div className="ca-resets-early">{early}</div>}
          <div className="ca-resets-foot">
            <Button size="sm" variant={early ? 'secondary' : 'primary'} onClick={() => setAsking({ credit: shown, at: performance.now() })}>
              Use a reset…
            </Button>
          </div>
        </>
      )}
    </div>
  );
}

function ExpiringReset({ resets: r, credit, meters, now, onUse, onLetExpire }: { resets: Resets; credit: ResetCredit; meters: Meter[]; now: number; onUse: () => void; onLetExpire: () => void }) {
  const shownAt = useRef(0);
  useEffect(() => {
    shownAt.current = performance.now();
  }, [credit.id]);
  return (
    <div className="ca-resets">
      <div className="ca-resets-title">
        <Icon name="history" size={14} stroke={2} />
        <span>{expiringTitle(r, credit, now)}</span>
      </div>
      <div className="ca-resets-text" title={credit.description ?? undefined}>
        {expiringNote(r, meters, now)}
      </div>
      <div className="ca-resets-foot">
        {r.usesAt != null && (
          <Button size="sm" variant="secondary" onClick={onLetExpire}>
            Let it expire
          </Button>
        )}
        <Button
          size="sm"
          variant="primary"
          onClick={() => {
            if (performance.now() - shownAt.current >= CONFIRM_AFTER_MS) onUse();
          }}
        >
          Use it now
        </Button>
      </div>
    </div>
  );
}

function UsedReset({ account, used, now }: { account: string; used: Used; now: number }) {
  return (
    <div className="ca-resets">
      <div className="ca-resets-title">
        <Icon name="history" size={14} stroke={2} />
        <span>{USED_TITLE}</span>
      </div>
      <div className="ca-resets-text">{usedNote(account, used, now)}</div>
    </div>
  );
}

/** What was said already, by `ResetNews.ids`: a few are enough, as each is news for a day. */
const TOLD_KEY = 'codealong.toldResets';
const TOLD_KEPT = 20;

/** The card that opened by itself for a reset, over its account's chip in `row`, whose chips are
 *  its children in `usage`'s order; and what closes it for good, for the account it's about. `peek`
 *  is the card the pointer brought up, which takes its place meanwhile, and `hide` puts that away. */
export function useResetNews(row: RefObject<HTMLElement | null>, resets: Resets[] | undefined, usage: Usage[], now: number, peek: unknown, hide: (now: boolean) => void) {
  const [told, setTold] = useStored<string[]>(TOLD_KEY, strings, []);
  const news = resetNews(resets, usage, now, told);
  const account = news?.account;
  const at = usage.findIndex((u) => u.account === account);
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  // The chip the card stands over, once it's drawn.
  useLayoutEffect(() => {
    setAnchor(at < 0 ? null : ((row.current?.children[at] as HTMLElement | undefined) ?? null));
  }, [row, at, account]);
  // The card places itself as it draws, and its chip moves with the window and the row.
  const [, place] = useState(0);
  const up = !!news && !!anchor;
  useEffect(() => {
    const el = row.current;
    if (!up || !el) return;
    const again = () => place((n) => n + 1);
    el.addEventListener('scroll', again, { passive: true });
    window.addEventListener('resize', again);
    return () => {
      el.removeEventListener('scroll', again);
      window.removeEventListener('resize', again);
    };
  }, [row, up]);
  const close = () => {
    hide(true);
    if (news) setTold((t) => [...t, ...news.ids].slice(-TOLD_KEPT));
  };
  useDismiss(null, close, { when: up && !peek, inside: () => true });
  return { news: account && anchor ? { account, anchor } : null, closerOf: (of: string) => (up && of === account ? close : undefined) };
}
