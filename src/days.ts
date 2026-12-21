// The order a list sorted by time goes in (Sessions by start, PRs by when they were opened, todos
// by when they were added): the newest first, under the list's own headings.

/** The newest first, by `at`, then by `key` so equal times keep one order. */
export function newestFirst<T>(rows: T[], at: (r: T) => number, key: (r: T) => string): T[] {
  return [...rows].sort((a, b) => at(b) - at(a) || key(a).localeCompare(key(b)));
}
