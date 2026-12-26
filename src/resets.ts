// The limit resets an account holds, as the engine reads them (resets.rs): which accounts' cards
// list them (any that holds one), which the status bar marks and offers to use one of (only once
// close to a limit, or a day before one expires), what the card says of one Codealong uses by
// itself before it's lost (expiring.rs), and the words it uses.
import { agoPhrase, count, duration, resetsPhrase } from './format';
import type { Meter, ResetCredit, Resets, Usage } from './types';

const DAY = 24 * 60 * 60 * 1000;

/** How full a limit is before an account is close enough to its limits to show its reset option:
 *  where a meter turns to warning (usage.rs `severity`). */
export const CLOSE_TO_LIMIT = 75;

/** An account's reading, when it's been read. */
export function resetsOf(list: Resets[] | undefined, account: string): Resets | undefined {
  return list?.find((r) => r.account === account);
}

/** The account holds at least one reset. */
export function holds(r: Resets | undefined): r is Resets {
  return !!r && r.available > 0;
}

/** Whether any of the account's limits is close to running out (at warning or critical, or at
 *  least CLOSE_TO_LIMIT% used). Unread accounts have no meters and aren't close. */
export function closeToLimit(meters: Meter[]): boolean {
  return meters.some((m) => m.severity !== 'normal' || m.percent >= CLOSE_TO_LIMIT);
}

/** The resets `u`'s card lists: whenever it's signed in and holds some, close to a limit or not,
 *  so hovering its chip says they're there (asked 2026-12-14). */
export function held(list: Resets[] | undefined, u: Usage): Resets | undefined {
  if (u.needsSignIn) return undefined;
  const r = resetsOf(list, u.account);
  return holds(r) ? r : undefined;
}

/** The first to expire, once it will within a day, when Codealong can use it. */
export function expiresSoon(r: Resets | undefined, now: number): ResetCredit | undefined {
  if (!r || !usable(r)) return undefined;
  const first = r.credits[0];
  return first.expiresAt != null && first.expiresAt > now && first.expiresAt - now <= DAY ? first : undefined;
}

/** The resets `u`'s chip marks and its card offers to use: held, and only once it's close to a
 *  limit (asked 2026-11-27) or one expires within a day (asked 2026-12-25). */
export function offered(list: Resets[] | undefined, u: Usage, now: number): Resets | undefined {
  const r = held(list, u);
  return r && (closeToLimit(u.meters) || expiresSoon(r, now)) ? r : undefined;
}

/** The reset of `u`'s that Codealong used by itself within the last day, which its card says. */
export function usedLately(list: Resets[] | undefined, u: Usage, now: number): NonNullable<Resets['used']> | undefined {
  const used = u.needsSignIn ? undefined : resetsOf(list, u.account)?.used;
  return used && now - used.at < DAY ? used : undefined;
}

/** What an account's card opens by itself to say, once: that Codealong is about to use a reset, or
 *  that it has. */
export interface ResetNews {
  /** What having seen each thing it says is remembered by. */
  ids: string[];
  account: string;
}

/** The first account with something to say that isn't in `seen`. One you let expire, or with the
 *  setting off, has nothing to say. */
export function resetNews(list: Resets[] | undefined, usage: Usage[], now: number, seen: string[]): ResetNews | undefined {
  for (const u of usage) {
    const used = usedLately(list, u, now);
    const r = held(list, u);
    const soon = r?.usesAt != null ? expiresSoon(r, now) : undefined;
    const ids = [used && `used:${used.credit}`, soon && `expiring:${soon.id}`];
    const fresh = ids.filter((i): i is string => !!i && !seen.includes(i));
    if (fresh.length) return { ids: fresh, account: u.account };
  }
  return undefined;
}

/** The heading over a reset that expires within a day: `Limit reset expires in 5h`. */
export function expiringTitle(r: Resets, credit: ResetCredit, now: number): string {
  const which = r.available === 1 ? 'Limit reset' : `1 of ${r.available} limit resets`;
  return `${which} expires ${expiryPhrase(credit.expiresAt ?? now, now)}`;
}

/** What's to become of it. */
export function expiringNote(r: Resets, meters: Meter[], now: number): string {
  if (r.letExpire) return 'You said to let it expire.';
  if (r.usesAt == null) return 'It’s lost unless you use it before then.';
  if (r.usesAt > now) return `Codealong uses it ${resetsPhrase(r.usesAt, now)}, so it isn’t lost: ${r.account}’s limits go back to empty.`;
  // The engine's `frees_some`: under 1% used, a reset would put nothing back.
  if (meters.length > 0 && meters.every((m) => m.percent < 1)) return `Nothing of ${r.account}’s limits is used, so there’s nothing to reset. Codealong uses it if that changes before then.`;
  return `Codealong is using it, so it isn’t lost: ${r.account}’s limits go back to empty.`;
}

/** What the card says of one Codealong used by itself. */
export const USED_TITLE = 'Codealong used a limit reset';
export function usedNote(account: string, used: NonNullable<Resets['used']>, now: number): string {
  return `Used ${agoPhrase(used.at, now)}, before it expired. ${account}’s limits went back to empty.`;
}

/** What a card listing resets says in place of Use a reset while no limit is close to running out. */
export const LATER_NOTE = 'Once a limit is close to running out, you can use one here.';

/** Its card offers Use a reset: Codealong can use one, and knows which (a use names it). One the
 *  provider only counts, its card says why not. */
export function usable(r: Resets | undefined): boolean {
  return holds(r) && r.canUse && r.credits.length > 0;
}

/** Its heading in the chip's card: `3 limit resets`. */
export function resetsTitle(r: Resets): string {
  return count(r.available, 'limit reset');
}

/** When a reset can no longer be used: `in 5h` within a day, else `Nov 30`. */
export function expiryPhrase(at: number, now: number): string {
  if (at <= now) return 'now';
  if (at - now < DAY) return `in ${duration(now, at)}`;
  return new Date(at).toLocaleDateString('en-US', { month: 'short', day: 'numeric' });
}

/** What they are and when the first runs out: `Full resets · the first expires Nov 30`. */
export function heldNote(r: Resets, now: number): string {
  const titles = [...new Set(r.credits.map((c) => c.title).filter((t): t is string => !!t))];
  const kind = titles.length === 1 ? (r.available === 1 ? titles[0] : `${titles[0]}s`) : null;
  const first = r.credits.find((c) => c.expiresAt != null)?.expiresAt;
  const expires = first == null ? null : `${r.available === 1 ? 'expires' : 'the first expires'} ${expiryPhrase(first, now)}`;
  const said = [kind, expires].filter((s): s is string => !!s).join(' · ');
  return said ? said.charAt(0).toUpperCase() + said.slice(1) : 'Each puts the plan’s limits back to empty';
}

/** A word of caution when the account's limits are far from full, so a reset now would free
 *  little; null when one is close to its limit. */
export function earlyNote(meters: Meter[]): string | null {
  if (meters.length === 0) return null;
  const fullest = Math.max(...meters.map((m) => m.percent));
  return fullest < 50 ? `Its fullest limit is at ${Math.round(fullest)}%, so a reset now would free little.` : null;
}
