// The main window's status bar along its foot: one chip per account, in config order, and in its
// far corner the heartbeat of every model call (Pulse.tsx). Each limit shows how full it is and
// how long until it resets, after a clock once it's past RESET_CLOCK_ABOVE,
// where the reset is worth a glance. Per-model limits, like Fable's weekly limit, are marked with
// sparkles and their model's name where a chip shows them beside its others; a chip that shows
// just one doesn't name it (`cursor Cursor`, `antigravity Gemini` said little), and its tooltip
// and card do.
// Claude numbers are read every 5 minutes; Codex numbers arrive with each Codex turn, and with
// each read of its resets.
//
// A chip dragged sideways puts its account in another place: the others make way as it goes, and
// letting go writes the new order into config.toml (config.rs `with_account_order`), which
// Settings lists the accounts in too. The chips show it at once, before the board comes back.
//
// When the chips don't all fit, each shows only the limit it's closest to running out of, and
// hovering it shows all of them in a card; when those don't fit either, that limit's bar and number
// alone (`fitFor`). When even those don't fit, the row scrolls sideways (the mouse wheel scrolls
// it too).
//
// A toast (Toasts.tsx) lies over the end of the chips' row, beside the bar's end, where there's room
// for it whatever view the window shows, and over nothing it lists. It takes no room from the chips,
// which stay as they are under it: when they made room for it, stepping down as it came and back
// once it went, the whole row moved twice for every toast.
//
// An account whose provider may train on what it sends (training.ts) has its chip in the
// attention colors with a shield on it, and its hover card says why, turns training off where
// Codealong can, and opens the provider's settings page; that card stays up while the pointer is
// on it.
//
// An account that holds limit resets (resets.ts) has a card that says how many and when the first
// runs out. Once it's close to a limit (warning/critical, or at least 75% used) its chip has a
// counterclockwise clock too, and the card has Use a reset, which asks again in the card before
// it spends one, the first to expire; until then the card says it will. A day before one expires
// the card opens by itself to say Codealong will use it, and again once it has (AccountResets.tsx).
//
// An account whose command line isn't the newest there is (cliVersions.ts) has an arrow on its chip,
// and a card that says which is out and what's here, with Update, which brings it up to date for
// every account that runs it. A chip that's up to date says so in its tooltip and card.

import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { hasDefaultControls, skipsAriaPhrase } from '../accountDefaults';
import { alsoUpdated, behind, cliVersionOf, updateText, updateTitle, versionWords, type Behind } from '../cliVersions';
import { agoPhrase, resetsPhrase, untilShort } from '../format';
import { usageNote } from '../harness';
import { held, offered, resetsTitle, usable, USED_TITLE, usedLately } from '../resets';
import { cardTitle, flagged, flagSummary, trainingOf } from '../training';
import type { AccountDefaultChange, AccountDefaultSaved, AccountDefaults, CliVersion, DeviceView, Harness, Load, Meter, Resets, Severity, Training, Usage } from '../types';
import { AccountDefaultsSection, useAccountDefaults } from './AccountDefaults';
import { UsageCardPrivacy } from './AccountPrivacy';
import { AccountResets, resetsLabel, useResetNews } from './AccountResets';
import { Pulse } from './Pulse';
import { Button, cx, Icon } from './primitives';
import { useDismiss } from './useDismiss';
import { useSort, type SortProps } from './useSort';
import { pinch } from '../platform';

/** How long the pointer rests on a chip before its card shows; moving between chips while a card
 *  is up, or just after, switches straight away. */
const SHOW_MS = 150;
const HIDE_MS = 120;
const WARM_MS = 400;
/** A row showing less than it could shows more again only with this much room to spare, so a
 *  reset time growing by a character near the edge doesn't flip it back and forth. */
const SLACK = 16;

export function meterTitle(m: Meter, now: number): string {
  const reset = m.resetsAt ? `, resets ${resetsPhrase(m.resetsAt, now)}` : '';
  return `${m.window}: ${Math.round(m.percent)}% used${reset}`;
}

/** When a limit resets, in words, for the Accounts dialog and the chips' cards. */
export function resetNote(m: Meter, now: number): string {
  return m.resetsAt ? `Resets ${resetsPhrase(m.resetsAt, now)}` : m.percent > 0 ? 'No reset pending' : 'Not started';
}

const RANK: Record<Severity, number> = { normal: 0, warning: 1, critical: 2 };

/** The limit an account is closest to running out of: the one its harness warns about most,
 *  then the fullest. The first listed wins a tie. */
export function headlineMeter(meters: Meter[]): Meter | null {
  let best: Meter | null = null;
  for (const m of meters) {
    const rank = RANK[m.severity];
    if (!best || rank > RANK[best.severity] || (rank === RANK[best.severity] && m.percent > best.percent)) best = m;
  }
  return best;
}

/** How much of its limits each chip shows: all of them; the one it's closest to running out of,
 *  with its window and reset (`one`); or that one's bar and number alone (`tight`). */
export type Fit = 'all' | 'one' | 'tight';
const FITS: Fit[] = ['all', 'one', 'tight'];

/** The most the row can show in `room`, given how wide the chips are showing all their limits and
 *  showing one. It shows more again than it does `now` only with some room to spare. */
export function fitFor(now: Fit, needs: { all: number; one: number }, room: number): Fit {
  const fits = (fit: Fit, needed: number) => needed <= (FITS.indexOf(fit) < FITS.indexOf(now) ? room - SLACK : room);
  if (fits('all', needs.all)) return 'all';
  if (fits('one', needs.one)) return 'one';
  return 'tight';
}

/** How full a limit is, in percent as its chip shows it, before the chip's clock marks its reset. */
const RESET_CLOCK_ABOVE = 70;

/** Whether a chip marks when a limit resets with a clock: when it has a reset, and once the
 *  percent the chip shows is over RESET_CLOCK_ABOVE (70.2% reads 70% and doesn't; 70.6% reads 71%
 *  and does). Below that the chip still says how long until it resets, without the clock. */
export function chipClocksReset(m: Meter): boolean {
  return !!m.resetsAt && Math.round(m.percent) > RESET_CLOCK_ABOVE;
}

/** Compact inside a chip; full, with its reset time underneath, in the Accounts dialog. A compact
 *  one `unnamed` leaves its label out (a model's limit alone in its chip), and one without `clock`
 *  says how long until it resets without the clock (a limit with room left in it). */
export function UsageMeter({ meter: m, now, compact = true, titled = true, unnamed = false, clock = true }: { meter: Meter; now: number; compact?: boolean; titled?: boolean; unnamed?: boolean; clock?: boolean }) {
  const pct = Math.round(m.percent);
  const title = meterTitle(m, now);
  const fill = <span className="ca-meter-fill" style={{ width: `${Math.min(100, Math.max(0, m.percent))}%` }} />;
  const label = (
    <span className="ca-meter-label">
      {m.model && <Icon name="sparkles" size={compact ? 11 : 12} />}
      <span>{compact ? m.label : m.window}</span>
    </span>
  );
  const cls = cx('ca-meter', compact && 'is-compact', `is-${m.severity}`, m.model && 'is-model');
  if (compact) {
    // Phrasing content only: the chip around it is a button, and names it for screen readers.
    return (
      <span className={cls} title={titled ? title : undefined}>
        {!unnamed && label}
        <span className="ca-meter-track">{fill}</span>
        <span className="ca-meter-value">{pct}%</span>
        {m.resetsAt ? (
          <span className="ca-meter-reset">
            {clock && <Icon name="clock" size={10} stroke={2} />}
            {untilShort(m.resetsAt, now)}
          </span>
        ) : (
          <span className="ca-meter-reset" />
        )}
      </span>
    );
  }
  return (
    <div className={cls} role="meter" aria-label={title} aria-valuenow={pct} aria-valuemin={0} aria-valuemax={100}>
      <div className="ca-meter-head">
        {label}
        <span className="ca-meter-value">{pct}%</span>
      </div>
      <div className="ca-meter-track">{fill}</div>
      <div className="ca-meter-foot">{resetNote(m, now)}</div>
    </div>
  );
}

/** Where an account's numbers came from, for tooltips. */
export function asOfPhrase(u: Usage, now: number): string | null {
  if (!u.asOf) return null;
  // Codex's come with its turns and with each read of its resets, not on a clock.
  return u.harness === 'codex' ? `Reported by Codex ${agoPhrase(u.asOf, now)}` : `Read ${agoPhrase(u.asOf, now)}`;
}

/** A failed refresh keeps the last numbers; they're dimmed and the tooltip or card says why. */
function isStale(u: Usage): boolean {
  return !!u.error && u.meters.length > 0;
}

interface ChipProps {
  usage: Usage;
  now: number;
  /** How much of its limits it shows; the card shows them all when that isn't all. */
  fit?: Fit;
  /** A hidden copy that measures how wide the chip is at `fit`. */
  measure?: boolean;
  onOpen?: () => void;
  onSignIn?: () => void;
  /** The pointer or keyboard focus arrived on a chip with a card (collapsed, flagged for
   *  training, or holding resets), or left it. */
  onPeek?: (el: HTMLElement) => void;
  onUnpeek?: () => void;
  /** Its provider may train on it (`flagged`): the chip says so, and its card says why. */
  training?: Training;
  /** It holds limit resets (`held`): its card lists them. */
  resets?: Resets;
  /** And it's close to a limit, or one is about to expire (`offered`): the chip marks it with a
   *  clock. */
  marksResets?: boolean;
  /** Codealong used one by itself within the day (`usedLately`): its card says so. */
  usedReset?: boolean;
  /** Its command line's version; one that's `behind` marks the chip, and its card has Update. */
  version?: CliVersion;
  /** Default mode/model/effort/start settings for this account (`account_defaults.rs`). */
  defaults?: AccountDefaults;
  sort?: SortProps;
}

function AccountChip({ usage: u, now, fit = 'all', measure = false, onOpen, onSignIn, onPeek, onUnpeek, training, resets, marksResets, usedReset, version, defaults: acctDefaults, sort }: ChipProps) {
  const plain = u.error?.replace(/`/g, '') ?? '';
  const email = u.signedInAs?.email;
  // Signed out, the last reading of whether it's trained on still stands, and its card with it.
  const trainingPeeks = !!training && !measure;
  if (u.needsSignIn) {
    return (
      <button
        type="button"
        className={cx('ca-uchip', 'is-attn', training && 'is-training', sort?.className)}
        style={sort?.style}
        title={measure ? undefined : [email, `${plain}. Click to sign in`].filter(Boolean).join(' · ')}
        onClick={onSignIn}
        onPointerDown={sort?.onPointerDown}
        onMouseEnter={trainingPeeks ? (e) => onPeek?.(e.currentTarget) : undefined}
        onMouseLeave={trainingPeeks ? onUnpeek : undefined}
      >
        <span className="ca-uchip-name">{u.account}</span>
        <span className="ca-uchip-signin">
          <Icon name="alert" size={12} stroke={2} />
          Sign in
        </span>
        {training && <Icon name="shield-off" size={12} stroke={2} />}
      </button>
    );
  }
  const stale = isStale(u);
  const runs = versionWords(u.harness, version);
  const updates = behind(version);
  const about = [u.account, u.plan, email, runs, asOfPhrase(u, now), stale ? plain : null].filter(Boolean).join(' · ');
  // The label stands in for everything the chip shows, the note in place of meters included.
  const summary = u.meters.length ? u.meters.map((m) => meterTitle(m, now)).join('; ') : usageNote(u);
  const headline = fit !== 'all' ? headlineMeter(u.meters) : null;
  const shown = headline ? [headline] : u.meters;
  const hasDefaults = hasDefaultControls(acctDefaults);
  const skips = skipsAriaPhrase(acctDefaults);
  // A chip with a card (collapsed, flagged for training, holding resets, with an update, or with
  // editable defaults) says there everything its tooltip would, so it has none.
  const peeks = ((!!headline || !!resets || !!usedReset || updates || hasDefaults) && !measure) || trainingPeeks;
  return (
    <button
      type="button"
      className={cx('ca-uchip', fit === 'tight' && 'is-tight', stale && 'is-stale', training && 'is-training', sort?.className)}
      style={sort?.style}
      title={measure || peeks ? undefined : `${about}. Click to start a session on it`}
      aria-label={`${u.account}${u.plan ? `, ${u.plan}` : ''}${email ? `, ${email}` : ''}${summary ? `. ${summary}` : ''}${skips ? `. ${skips}` : ''}${stale ? `. ${plain}` : ''}${training ? `. ${cardTitle(training)}: ${flagSummary(training)}` : ''}${resets ? `. ${resetsTitle(resets)}${!usable(resets) && resets.note ? `: ${resets.note}` : ''}` : ''}${usedReset ? `. ${USED_TITLE}` : ''}${updates ? `. ${runs}` : ''}`}
      onClick={onOpen}
      onPointerDown={sort?.onPointerDown}
      onMouseEnter={peeks ? (e) => onPeek?.(e.currentTarget) : undefined}
      onMouseLeave={peeks ? onUnpeek : undefined}
      onFocus={peeks ? (e) => e.currentTarget.matches(':focus-visible') && onPeek?.(e.currentTarget) : undefined}
      onBlur={peeks ? onUnpeek : undefined}
    >
      <span className="ca-uchip-name">{u.account}</span>
      {acctDefaults?.modeSkips && (
        <span className="ca-uchip-skips" aria-hidden="true">
          <Icon name="bolt" size={11} stroke={2} />
        </span>
      )}
      {shown.length > 0 ? (
        shown.map((m) => <UsageMeter key={m.key} meter={m} now={now} titled={!measure && !peeks} unnamed={!!m.model && shown.length === 1} clock={chipClocksReset(m)} />)
      ) : u.noLimits ? (
        // Nothing will ever show here, so it takes no room to say so; the words, and why, are on
        // hover.
        <span className="ca-uchip-none" title={measure ? undefined : [usageNote(u), plain].filter(Boolean).join('. ')}>
          <Icon name="gauge-off" size={10} stroke={2} />
        </span>
      ) : (
        <span className="ca-uchip-note" title={measure ? undefined : plain || undefined}>
          {usageNote(u)}
        </span>
      )}
      {stale && <Icon name="alert" size={12} />}
      {resets && marksResets && (
        <span className="ca-uchip-resets">
          <Icon name="history" size={12} stroke={2} />
        </span>
      )}
      {updates && (
        <span className="ca-uchip-update">
          <Icon name="circle-arrow-up" size={12} stroke={2} />
        </span>
      )}
      {training && <Icon name="shield-off" size={12} stroke={2} />}
    </button>
  );
}

/** What a card says of a newer command line, with Update. */
function UpdateNote({ harness, version: v, others, onUpdate }: { harness: Harness; version: Behind; others: string[]; onUpdate: () => void }) {
  return (
    <div className="ca-cli-update">
      <div className="ca-cli-update-title">
        <Icon name="circle-arrow-up" size={14} stroke={2} />
        <span>{updateTitle(harness, v)}</span>
      </div>
      <div className="ca-cli-update-text">{updateText(v, others)}</div>
      <div className="ca-cli-update-foot">
        <code title="What Update runs">{v.update}</code>
        <Button size="sm" variant="primary" onClick={onUpdate}>
          Update
        </Button>
      </div>
    </div>
  );
}

interface CardProps {
  usage: Usage;
  now: number;
  anchor: HTMLElement;
  /** Its limits are shown: the chip shows only the one closest to running out. */
  meters: boolean;
  /** Its provider may train on it, or local privacy checks fail: why, and what to do about it. */
  training?: Training;
  onFixPrivacy?: (account: string) => void;
  /** The limit resets it holds. */
  resets?: Resets;
  /** It's close to a limit (`offered`): the card offers Use a reset, and until then says it will. */
  offersReset?: boolean;
  /** Uses one of an account's resets, `credit` when it names one; how it went is the caller's to
   *  say. */
  onUseReset?: (account: string, credit?: string) => void;
  /** Lets one that's about to expire go unused. */
  onLetExpire?: (account: string, credit: string) => void;
  /** One Codealong used by itself within the day. */
  usedReset?: NonNullable<Resets['used']>;
  /** The card opened by itself: it has a button that closes it. */
  onClose?: () => void;
  /** Its command line's version: with a newer one out, the card has Update. */
  version?: CliVersion;
  /** The other accounts that update brings along. */
  others?: string[];
  onUpdateCli?: (account: string, harness: Harness) => void;
  onOpenUrl?: (url: string) => void;
  /** Editable defaults for this account (mode, model, effort, start place). */
  defaults?: AccountDefaults;
  terminal?: string;
  onSaveDefault?: (account: string, change: AccountDefaultChange) => Promise<AccountDefaultSaved>;
  onOpenSettings?: (account: string) => void;
  onOpenAccountSettings?: (account: string) => void;
  onPinChange?: (pinned: boolean) => void;
  /** The pointer came onto the card, or left it: one with buttons stays up while it's there. */
  onEnter?: () => void;
  onLeave?: () => void;
}

/** A chip's card over it: a collapsed chip's limits, all of them; for an account its provider
 *  may train on, why, with Turn off training and Open settings; for one holding limit resets,
 *  how many and when they run out, with Use a reset once a limit is close, which asks first since
 *  it spends one; for one whose command line has a newer version out, that with Update; and
 *  editable defaults for new sessions (mode, model, effort, start place). */
function UsageCard({ usage: u, now, anchor, meters, training: t, onFixPrivacy, resets: r, offersReset = false, onUseReset, onLetExpire, usedReset, onClose, version, others = [], onUpdateCli, onOpenUrl, defaults: acctDefaults, terminal = 'Terminal', onSaveDefault, onOpenSettings, onOpenAccountSettings, onPinChange, onEnter, onLeave }: CardProps) {
  const ref = useRef<HTMLDivElement>(null);
  // Over the chip, as the bar is at the window's foot, kept inside the window: no taller than the
  // room over the chip, so it never covers the chip or runs off the window's foot.
  useLayoutEffect(() => {
    const card = ref.current;
    if (!card) return;
    const r = anchor.getBoundingClientRect();
    card.style.maxHeight = `${Math.max(0, r.top - 14)}px`;
    card.style.left = `${Math.max(8, Math.min(r.left, window.innerWidth - card.offsetWidth - 8))}px`;
    card.style.top = `${Math.max(8, r.top - card.offsetHeight - 6)}px`;
  });
  const stale = isStale(u);
  const email = u.signedInAs?.email;
  const asOf = asOfPhrase(u, now);
  const runs = versionWords(u.harness, version);
  const newer = behind(version) ? version : undefined;
  const hasDefaults = hasDefaultControls(acctDefaults) && !!onSaveDefault;
  const acts = !!t || (offersReset && usable(r)) || !!newer || !!onClose || hasDefaults;
  const metaFoot = [asOf && (meters ? asOf : `Usage ${asOf.charAt(0).toLowerCase()}${asOf.slice(1)}`), !newer ? runs : null].filter(Boolean).join(' · ');
  return createPortal(
    <div
      ref={ref}
      className={cx('ca-ucard', 'ca-usage-popover', stale && 'is-stale', t && 'is-training', acts && 'has-buttons', hasDefaults && 'has-defaults')}
      role={acts ? 'group' : undefined}
      aria-label={acts ? `${u.account}: ${[t && cardTitle(t), resetsLabel(r, usedReset, now), newer && updateTitle(u.harness, newer), hasDefaults && 'Account defaults'].filter(Boolean).join(', ')}` : undefined}
      aria-hidden={acts ? undefined : true}
      onMouseEnter={onEnter}
      onMouseLeave={onLeave}
    >
      <div className="ca-ucard-top">
        <div className="ca-ucard-head">
          <span className="ca-uchip-name">{u.account}</span>
          {u.plan && <span className="ca-ucard-plan">{u.plan}</span>}
          {onClose && <Button variant="ghost" size="sm" icon="x" className="ca-ucard-close" aria-label="Close" title="Close (esc)" onClick={onClose} />}
        </div>
        {email && <div className="ca-ucard-email">{email}</div>}
      </div>
      {t && <UsageCardPrivacy training={t} now={now} onFix={onFixPrivacy} onOpenUrl={onOpenUrl} />}
      {meters && (
        <div className="ca-ucard-meters">
          {u.meters.map((m) => (
            <div key={m.key} className={cx('ca-meter', 'is-compact', `is-${m.severity}`, m.model && 'is-model')}>
              <span className="ca-meter-label">
                {m.model && <Icon name="sparkles" size={11} />}
                <span>{m.label}</span>
              </span>
              <span className="ca-meter-track">
                <span className="ca-meter-fill" style={{ width: `${Math.min(100, Math.max(0, m.percent))}%` }} />
              </span>
              <span className="ca-meter-value">{Math.round(m.percent)}%</span>
              <span className="ca-ucard-reset">{resetNote(m, now)}</span>
            </div>
          ))}
        </div>
      )}
      <AccountResets usage={u} now={now} resets={r} offers={offersReset} used={usedReset} onUse={onUseReset} onLetExpire={onLetExpire} />
      {newer && <UpdateNote harness={u.harness} version={newer} others={others} onUpdate={() => onUpdateCli?.(u.account, u.harness)} />}
      {/* The chip has no tooltip once it has a card, so a failed read is said here either way. */}
      {stale && (
        <div className="ca-ucard-error">
          <Icon name="alert" size={12} />
          <span>{u.error?.replace(/`/g, '')}</span>
        </div>
      )}
      {hasDefaults && acctDefaults && onSaveDefault && (
        <AccountDefaultsSection
          account={u.account}
          harness={u.harness}
          defaults={acctDefaults}
          terminal={terminal}
          onSave={onSaveDefault}
          onPinChange={onPinChange ?? (() => {})}
        />
      )}
      {hasDefaults ? (
        <div className="ca-defaults-foot">
          <span title={metaFoot || undefined}>{metaFoot}</span>
          <span className="ca-defaults-links">
            {onOpenSettings && (
              <button type="button" className="ca-linkbtn" onClick={() => onOpenSettings(u.account)}>
                Settings ›
              </button>
            )}
            {acctDefaults?.settingsPath && onOpenAccountSettings && (
              <button type="button" className="ca-linkbtn" title={`Open ${acctDefaults.settingsPath}`} onClick={() => onOpenAccountSettings(u.account)}>
                Open settings
              </button>
            )}
          </span>
        </div>
      ) : (
        <>
          {/* Without its limits, the card says whose time this is: the training setting has its own. */}
          {asOf && <div className="ca-ucard-foot">{meters ? asOf : `Usage ${asOf.charAt(0).toLowerCase()}${asOf.slice(1)}`}</div>}
          {!newer && runs && <div className="ca-ucard-foot">{runs}</div>}
        </>
      )}
    </div>,
    document.body,
  );
}

/** Which chip's card is up, with the rest period before it shows and after it goes. While `pin`
 *  is true (e.g. a portal dropdown inside the card is open), hover transitions stay ignored until
 *  either unpinned or dismissed outright (`hide(true)`). */
function usePeek() {
  const [peek, setPeek] = useState<{ account: string; anchor: HTMLElement } | null>(null);
  const timer = useRef(0);
  const pinned = useRef(false);
  // Until when a new chip's card shows at once: always while one is up, briefly after.
  const warmUntil = useRef(0);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const pin = useCallback((on: boolean) => {
    pinned.current = on;
  }, []);
  const show = (account: string, anchor: HTMLElement) => {
    if (pinned.current) return;
    window.clearTimeout(timer.current);
    const go = () => {
      warmUntil.current = Infinity;
      setPeek({ account, anchor });
    };
    if (performance.now() < warmUntil.current) go();
    else timer.current = window.setTimeout(go, SHOW_MS);
  };
  // One function for good (it reads only the refs), so the effects that put the card away can
  // name it without running again.
  const hide = useCallback((now = false) => {
    if (!now && pinned.current) return;
    if (now) pinned.current = false;
    window.clearTimeout(timer.current);
    const go = () => {
      if (warmUntil.current === Infinity) warmUntil.current = performance.now() + WARM_MS;
      setPeek(null);
    };
    if (now) go();
    else timer.current = window.setTimeout(go, HIDE_MS);
  }, []);
  // The pointer came onto the card on its way from the chip: it stays.
  const keep = useCallback(() => window.clearTimeout(timer.current), []);
  return { peek, show, hide, keep, pin };
}

/** The accounts in `order`; any it doesn't name come after, as they were. */
export function inOrder(usage: Usage[], order: string[]): Usage[] {
  const at = (u: Usage) => {
    const i = order.indexOf(u.account);
    return i < 0 ? order.length : i;
  };
  return [...usage].sort((a, b) => at(a) - at(b));
}

/** Whether the board lists the accounts `order` names in that order. */
export function listsInOrder(usage: Usage[], order: string[]): boolean {
  const listed = usage.map((u) => u.account).filter((a) => order.includes(a));
  return listed.join('\n') === order.filter((a) => listed.includes(a)).join('\n');
}

/** Runs `before` right before invoking `fn`, returning `undefined` when `fn` isn't provided. */
function runAfter<A extends unknown[]>(before: () => void, fn?: (...args: A) => void): ((...args: A) => void) | undefined {
  return fn
    ? (...args: A) => {
        before();
        fn(...args);
      }
    : undefined;
}

/** Derives what a peeked chip's `UsageCard` should display and whether it has interactive buttons. */
function peekCardState(
  peeked: Usage | undefined,
  opts: {
    fit: Fit;
    now: number;
    training?: Training[];
    resets?: Resets[];
    cliVersions?: CliVersion[];
    defaults?: AccountDefaults;
    canSaveDefault: boolean;
  },
) {
  if (!peeked) return null;
  const t = trainingOf(opts.training, peeked.account);
  const flaggedTraining = flagged(t) ? t : undefined;
  const heldResets = held(opts.resets, peeked);
  const offers = !!offered(opts.resets, peeked, opts.now);
  const used = usedLately(opts.resets, peeked, opts.now);
  const version = cliVersionOf(opts.cliVersions, peeked.account);
  const updates = behind(version);
  const hasDefaults = opts.canSaveDefault && hasDefaultControls(opts.defaults);
  // A card in place of the chip's tooltip (flagged for training, holding resets, with an
  // update, or with editable defaults) lists its limits even when the chip shows them all, since
  // the chip may leave a model's name out.
  const meters = (opts.fit !== 'all' || !!flaggedTraining || !!heldResets || !!used || updates || hasDefaults) && peeked.meters.length > 0;
  // A card with buttons stays up while the pointer is on it.
  const acts = !!flaggedTraining || (offers && usable(heldResets)) || updates || hasDefaults;
  return { flagged: flaggedTraining, held: heldResets, offers, used, version, defaults: opts.defaults, meters, acts, visible: meters || acts || !!heldResets || !!used };
}

interface StatusBarProps {
  usage: Usage[];
  now: number;
  /** An account opens New session on it. The heartbeat opens Analytics. */
  onQuick: (account: string) => void;
  onAnalytics: () => void;
  onSignIn: (account: string) => void;
  /** Whether each account's provider may train on it, for the flags (training.ts). */
  training?: Training[];
  /** Fixes all fixable privacy checks (cloud and local) for an account; how it went is the caller's to say. */
  onFixPrivacy?: (account: string) => void;
  /** The limit resets each account holds, for the marks and cards (resets.ts). */
  resets?: Resets[];
  /** Uses one of an account's resets; how it went is the caller's to say. */
  onUseReset?: (account: string, credit?: string) => void;
  /** Lets one that's about to expire go unused; how it went is the caller's to say. */
  onLetExpire?: (account: string, credit: string) => void;
  /** Whether each account's command line is the newest there is, for the marks and cards. */
  cliVersions?: CliVersion[];
  /** Brings an account's command line up to date; how it went is the caller's to say. */
  onUpdateCli?: (account: string, harness: Harness) => void;
  /** Opens a provider's settings page. */
  onOpenUrl?: (url: string) => void;
  /** Default mode, model, effort and start place per account (`account_defaults.rs`). */
  defaults?: AccountDefaults[];
  /** Configured terminal name, for the Starts in segmented control. */
  terminal?: string;
  /** Saves one default setting for an account, returning the refreshed reading and file path. */
  onSaveDefault?: (account: string, change: AccountDefaultChange) => Promise<AccountDefaultSaved>;
  /** Opens Settings › Accounts focused on `account`. */
  onOpenSettings?: (account: string) => void;
  /** Opens `account`'s native harness settings file in the configured editor. */
  onOpenAccountSettings?: (account: string) => void;
  /** The board hasn't been read yet, so it lists no accounts, though config.toml may have some. */
  loading?: boolean;
  /** What isn't working in the background (`ui/Notices.tsx`), at the bar's end. */
  notices?: ReactNode;
  /** The window's toast (Toasts.tsx), over the end of the chips' row, which stays as it is under it. */
  toast?: ReactNode;
  /** Puts the accounts in this order in config.toml; a failure is the caller's to say, and the
   *  chips go back. */
  onReorder?: (accounts: string[]) => Promise<void>;
  /** How busy this machine is and how full its disk (load.rs): on the heartbeat, or a gauge
   *  until the first reading. */
  load?: Load | null;
  /** Your other machines, for its card to say how busy each is. */
  machines?: readonly DeviceView[];
}

export function StatusBar({ usage: board, now, onQuick, onAnalytics, onSignIn, training, onFixPrivacy, resets, onUseReset, onLetExpire, cliVersions, onUpdateCli, onOpenUrl, defaults: boardDefaults, terminal = 'Terminal', onSaveDefault, onOpenSettings, onOpenAccountSettings, loading, notices, toast, onReorder, load, machines }: StatusBarProps) {
  const { defaultsFor, saveDefault: handleSaveDefault } = useAccountDefaults(boardDefaults, onSaveDefault);
  // The order a drag left the chips in, until the board lists them so.
  const [order, setOrder] = useState<string[] | null>(null);
  const usage = order ? inOrder(board, order) : board;
  useEffect(() => {
    if (order && listsInOrder(board, order)) setOrder(null);
  }, [board, order]);
  const row = useRef<HTMLDivElement>(null);
  const measureAll = useRef<HTMLDivElement>(null);
  const measureOne = useRef<HTMLDivElement>(null);
  const [fit, setFit] = useState<Fit>('all');
  // Which ends have chips scrolled past them, for the fades there.
  const [clipped, setClipped] = useState({ start: false, end: false });
  const { peek, show, hide, keep, pin } = usePeek();
  const names = usage.map((u) => u.account);
  const accounts = names.join('\n');
  const sort = useSort<string>(
    row,
    '.ca-uchip',
    'x',
    () => hide(true),
    (next) => {
      setOrder(next);
      // The caller says why it failed.
      onReorder?.(next).catch(() => setOrder(null));
    },
  );

  // Every chip is measured with all its limits and with one, in hidden copies, against the room
  // the row has.
  useLayoutEffect(() => {
    const el = row.current;
    const all = measureAll.current;
    const one = measureOne.current;
    if (!el || !all || !one) return;
    const check = () => {
      const style = getComputedStyle(el);
      const room = el.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
      setFit((f) => fitFor(f, { all: all.getBoundingClientRect().width, one: one.getBoundingClientRect().width }, room));
      const end = el.scrollWidth - el.clientWidth;
      setClipped((c) => {
        const next = { start: el.scrollLeft > 0.5, end: el.scrollLeft < end - 0.5 };
        return next.start === c.start && next.end === c.end ? c : next;
      });
    };
    check();
    // The chips change size as their numbers and reset times do, which moves the row's end.
    const observer = new ResizeObserver(check);
    observer.observe(el);
    observer.observe(all);
    observer.observe(one);
    for (const chip of Array.from(el.children)) observer.observe(chip);
    el.addEventListener('scroll', check, { passive: true });
    return () => {
      observer.disconnect();
      el.removeEventListener('scroll', check);
    };
  }, [accounts, fit]);

  // A mouse wheel only scrolls up and down; over this row it scrolls sideways. Trackpads swipe
  // sideways on their own.
  useEffect(() => {
    const el = row.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      if (pinch(e) || el.scrollWidth <= el.clientWidth || Math.abs(e.deltaY) <= Math.abs(e.deltaX)) return;
      e.preventDefault();
      el.scrollLeft += e.deltaY;
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    return () => el.removeEventListener('wheel', onWheel);
  }, []);

  // The card belongs to where the chip was: scrolling, a click, or the row opening up again puts
  // it away (except when defaults keep cards active at every fit).
  const hasAnyDefaults = (boardDefaults?.length ?? 0) > 0;
  useEffect(() => {
    if (fit === 'all' && !hasAnyDefaults) hide(true);
  }, [fit, hide, hasAnyDefaults]);
  const { news, closerOf } = useResetNews(row, resets, usage, now, peek, hide);
  // A chip's card, from the pointer on it, or else the one a reset opened by itself.
  const up = peek ?? news;
  const peeked = up ? usage.find((u) => u.account === up.account) : undefined;
  const card = peekCardState(peeked, {
    fit,
    now,
    training,
    resets,
    cliVersions,
    defaults: peeked ? defaultsFor(peeked.account) : undefined,
    canSaveDefault: !!handleSaveDefault,
  });
  const peekActs = !!card?.acts;
  // A press anywhere but on a card's buttons or its open model picker. Any key, which goes on to
  // do what it does, puts away a card that only shows; one with buttons goes on Escape, so Return
  // and Space work them.
  const closeNow = () => hide(true);
  useDismiss(null, closeNow, { when: !!peek, keys: peekActs ? 'escape' : 'any', inside: '.ca-usage-popover.has-buttons, .ca-defaults-menu' });
  useEffect(() => {
    const el = row.current;
    if (!el || !peek) return;
    const away = () => hide(true);
    el.addEventListener('scroll', away, { passive: true });
    window.addEventListener('resize', away);
    return () => {
      el.removeEventListener('scroll', away);
      window.removeEventListener('resize', away);
    };
  }, [peek, hide]);

  return (
    <div className="ca-statusbar" role="region" aria-label="Status bar">
      <div className="ca-statusbar-main">
        <div
          ref={row}
          className={cx('ca-statusbar-accts', clipped.start && 'is-clip-start', clipped.end && 'is-clip-end', sort.sorting && 'is-sorting')}
        >
          {usage.map((u, i) => {
            const t = trainingOf(training, u.account);
            return (
              <AccountChip
                key={u.account}
                usage={u}
                now={now}
                fit={fit}
                training={flagged(t) ? t : undefined}
                resets={held(resets, u)}
                marksResets={!!offered(resets, u, now)} usedReset={!!usedLately(resets, u, now)}
                version={cliVersionOf(cliVersions, u.account)}
                defaults={defaultsFor(u.account)}
                onOpen={() => onQuick(u.account)}
                onSignIn={() => onSignIn(u.account)}
                onPeek={(el) => {
                  if (!sort.sorting) show(u.account, el);
                }}
                onUnpeek={() => hide()}
                sort={onReorder ? sort.sortProps(i, names) : undefined}
              />
            );
          })}
          {usage.length === 0 && !loading && <span className="ca-uchip-note">No accounts yet.</span>}
        </div>
        <div className="ca-statusbar-toast">{toast}</div>
      </div>
      {(['all', 'one'] as const).map((f) => (
        <div key={f} ref={f === 'all' ? measureAll : measureOne} className="ca-statusbar-measure" aria-hidden="true">
          {usage.map((u) => {
            const t = trainingOf(training, u.account);
            return <AccountChip key={u.account} usage={u} now={now} fit={f} measure training={flagged(t) ? t : undefined} resets={held(resets, u)} marksResets={!!offered(resets, u, now)} usedReset={!!usedLately(resets, u, now)} version={cliVersionOf(cliVersions, u.account)} defaults={defaultsFor(u.account)} />;
          })}
        </div>
      ))}
      {peeked && up && card?.visible && (
        <UsageCard
          key={peeked.account}
          usage={peeked}
          now={now}
          anchor={up.anchor}
          meters={card.meters}
          training={card.flagged}
          resets={card.held}
          offersReset={card.offers}
          onOpenUrl={onOpenUrl}
          onFixPrivacy={runAfter(closeNow, onFixPrivacy)}
          onUseReset={(account, credit) => {
            hide(true);
            closerOf(account)?.();
            onUseReset?.(account, credit);
          }}
          onLetExpire={(account, credit) => {
            hide(true);
            closerOf(account)?.();
            onLetExpire?.(account, credit);
          }}
          usedReset={card.used}
          onClose={closerOf(peeked.account)}
          version={card.version}
          others={alsoUpdated(peeked.account, usage, cliVersions)}
          onUpdateCli={runAfter(closeNow, onUpdateCli)}
          defaults={card.defaults}
          terminal={terminal}
          onSaveDefault={handleSaveDefault}
          onOpenSettings={runAfter(closeNow, onOpenSettings)}
          onOpenAccountSettings={runAfter(closeNow, onOpenAccountSettings)}
          onPinChange={pin}
          onEnter={peekActs ? keep : undefined}
          onLeave={peekActs ? () => hide() : undefined}
        />
      )}
      <div className="ca-statusbar-end">
        {notices}
        <Pulse order={board.map((u) => u.account)} onOpen={onAnalytics} load={load} machines={machines} />
      </div>
    </div>
  );
}
