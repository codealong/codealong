// Times and text as the brand book asks: compact relative times, live durations, middle truncation.

const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;

/** Each way a date is written, made once: `toLocaleString` with options makes a formatter at each
 *  call, 100 µs of it in WebKit against 3 for one that's kept, and a list's rows each write one
 *  for a tooltip whenever they're drawn (2027-01-01). They hold the clock's time zone, so a new
 *  offset from UTC (a trip, summer time) has them made again. */
const writers = new Map<string, Intl.DateTimeFormat>();
let writtenAt: number | null = null;

/** `at` with what `as` names of it, as `new Date(at).toLocaleString('en-US', as)` writes it, or in
 *  the Mac's own words for a `locale` of null. */
export function dateText(at: number | Date, as: Intl.DateTimeFormatOptions, locale: 'en-US' | null = 'en-US'): string {
  // Said as `toLocaleString` says it: a formatter throws, and would take the list down with it.
  if (Number.isNaN(new Date(at).getTime())) return 'Invalid Date';
  const offset = new Date().getTimezoneOffset();
  if (offset !== writtenAt) {
    writers.clear();
    writtenAt = offset;
  }
  const key = `${locale} ${JSON.stringify(as)}`;
  let writer = writers.get(key);
  if (!writer) {
    writer = new Intl.DateTimeFormat(locale ?? undefined, as);
    writers.set(key, writer);
  }
  return writer.format(at);
}

const NUMBERS = new Intl.NumberFormat('en-US');

/** `12,345`, as `n.toLocaleString('en-US')` writes it, by one formatter for all. */
export const numberText = (n: number): string => NUMBERS.format(n);

/** `now`, `4m`, `2h`, `3d`, `9w`. */
export function ago(ts: number, now: number): string {
  const d = Math.max(0, now - ts);
  if (d < 45_000) return 'now';
  if (d < HOUR) return `${Math.max(1, Math.round(d / MIN))}m`;
  if (d < DAY) return `${Math.floor(d / HOUR)}h`;
  if (d < 100 * DAY) return `${Math.floor(d / DAY)}d`;
  return `${Math.floor(d / (7 * DAY))}w`;
}

/** `just now`, `4m ago`. */
export function agoPhrase(ts: number, now: number): string {
  const a = ago(ts, now);
  return a === 'now' ? 'just now' : `${a} ago`;
}

/** Elapsed time for running work: `<1m`, `14m`, `2h 5m`, `1d 3h`. */
export function duration(from: number, now: number): string {
  const d = Math.max(0, now - from);
  if (d < MIN) return '<1m';
  if (d < HOUR) return `${Math.floor(d / MIN)}m`;
  const h = Math.floor(d / HOUR);
  const m = Math.floor((d % HOUR) / MIN);
  if (d < DAY) return m ? `${h}h ${m}m` : `${h}h`;
  return `${Math.floor(d / DAY)}d ${h % 24}h`;
}

/** Compact single-unit elapsed time for a narrow row age column: `<1m`, `14m`, `2h`, `3d`, `2w`. */
export function elapsedShort(from: number, now: number): string {
  const d = Math.max(0, now - from);
  if (d < MIN) return '<1m';
  if (d < HOUR) return `${Math.floor(d / MIN)}m`;
  if (d < DAY) return `${Math.floor(d / HOUR)}h`;
  if (d < 100 * DAY) return `${Math.floor(d / DAY)}d`;
  return `${Math.floor(d / (7 * DAY))}w`;
}

/** Time until a reset, as short as it gets: `<1m`, `42m`, `5h`, `2d`, each to the nearest unit. */
export function untilShort(at: number, now: number): string {
  const d = at - now;
  if (d < MIN) return '<1m';
  if (d < HOUR - MIN / 2) return `${Math.round(d / MIN)}m`;
  if (d < DAY - HOUR / 2) return `${Math.round(d / HOUR)}h`;
  return `${Math.round(d / DAY)}d`;
}

/** When a limit resets: `in 42m`, `in 3h 10m`, then `Fri 10:59 PM` beyond a day. */
export function resetsPhrase(at: number, now: number): string {
  if (at <= now) return 'now';
  if (at - now < DAY) return `in ${duration(now, at)}`;
  return dateText(at, { weekday: 'short', hour: 'numeric', minute: '2-digit' });
}

/** Replaces `{ago:<ms>}` and `{for:<ms>}` tokens with live times. */
export function withTimes(text: string, now: number): string {
  return text.replace(/\{(ago|for):(-?\d+)\}/g, (_, kind: string, ms: string) =>
    kind === 'ago' ? agoPhrase(Number(ms), now) : duration(Number(ms), now),
  );
}

export function absolute(ts: number): string {
  return dateText(ts, { dateStyle: 'medium', timeStyle: 'short' }, null);
}

/** Shortens in the middle, keeping both ends, because the end is where branches differ. */
export function middleTruncate(s: string, max: number): string {
  if (s.length <= max) return s;
  const keep = max - 1;
  return `${s.slice(0, Math.ceil(keep / 2))}…${s.slice(s.length - Math.floor(keep / 2))}`;
}

/** `/Users/me/projects/x` → `~/projects/x`. */
export function tildePath(p: string): string {
  return p.replace(/^\/Users\/[^/]+(?=\/|$)/, '~');
}

export function count(n: number, word: string): string {
  return `${numberText(n)} ${word}${n === 1 ? '' : 's'}`;
}
