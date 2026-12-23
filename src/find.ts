// Finding a line in an agent menu (Picker.tsx `find`) by what you'd call it rather than how it's
// written: `claude 5.6`, `gpt6.3`, `opus-5-5`, `astra`, `neon low`. Every word typed has to be in
// a line, in any order, as a word of it, the start of one or a part of one; the best matches come
// first, those by a line's own name before those by what it would start on (`also`: Auto's).
//
// Only when no line has them all as typed are they looked for loosely: letters left out (`snnt`),
// a slip (`cluade`), or a version of a line that says none (`sonnet 5.6`, of an account whose
// Sonnet's version isn't known). So a word spelled right never brings lines that only resemble it.

export interface Findable {
  /** What it's called: its name, whose it is, the names it's written by. */
  text: string;
  /** What finds it after everything called that: what Auto would start. */
  also?: string;
  /** It's a model whose version isn't known: a version typed may be its own. */
  unversioned?: boolean;
  disabled?: boolean;
}

/** Lines found only by words that tell them apart, in the place of the one that stands for them. */
export interface FindableLine<T extends Findable> extends Findable {
  finer?: T[];
}

/** The words of `text`: a version is one (`5.6`, also from a model's id, `opus-5-6`), and a number
 *  starts one of its own (`gpt6.3`). */
export function findWords(text: string): string[] {
  const versions = text.toLowerCase().replace(/(\d)-(?=\d)/g, '$1.');
  return versions.match(/\d+(?:\.\d+)*\p{L}*|\p{L}+/gu) ?? [];
}

const isNumber = (w: string) => /^\d/.test(w);
const isVersion = (w: string) => /^[\d.]+$/.test(w);

/** Whether `text` says a version. */
export const hasVersion = (text: string): boolean => findWords(text).some(isVersion);

/** How well a word typed is one of a line's: 4 the same, 3 its start, 2 a part of it or a version
 *  without its dot, 0 not at all. */
function literal(typed: string, word: string): number {
  if (typed === word) return 4;
  if (isNumber(typed) || isNumber(word)) {
    // `5` is the start of 5.6, never of 56, and `56` is 5.6 typed fast.
    if (word.startsWith(typed) && !/\d/.test(word[typed.length])) return 3;
    return word.includes('.') && word.replace(/\./g, '') === typed ? 2 : 0;
  }
  if (word.startsWith(typed)) return 3;
  return typed.length > 1 && word.includes(typed) ? 2 : 0;
}

/** Whether `typed` is `word`, or the start of it, with letters left out or a slip or two. */
function loosely(typed: string, word: string): boolean {
  if (isNumber(typed) || isNumber(word) || typed.length < 3 || typed[0] !== word[0]) return slipped(typed, word);
  let at = 0;
  for (const c of word) if (c === typed[at]) at++;
  return at === typed.length || slipped(typed, word);
}

/** Whether `typed` is within a slip of `word` or its start (two in a long word): a letter wrong,
 *  missing or added, or two swapped. */
function slipped(typed: string, word: string): boolean {
  if (typed.length < 4 || isNumber(typed) || isNumber(word)) return false;
  const most = typed.length > 7 ? 2 : 1;
  for (let n = typed.length - most; n <= typed.length + most; n++) if (n > 0 && n <= word.length && slips(typed, word.slice(0, n)) <= most) return true;
  return false;
}

/** How many slips `a` is from `b` (optimal string alignment). */
function slips(a: string, b: string): number {
  const d = Array.from({ length: a.length + 1 }, (_, i) => Array.from({ length: b.length + 1 }, (_, j) => (i === 0 ? j : j === 0 ? i : 0)));
  for (let i = 1; i <= a.length; i++) {
    for (let j = 1; j <= b.length; j++) {
      d[i][j] = Math.min(d[i - 1][j] + 1, d[i][j - 1] + 1, d[i - 1][j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1));
      if (i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1]) d[i][j] = Math.min(d[i][j], d[i - 2][j - 2] + 1);
    }
  }
  return d[a.length][b.length];
}

/** How well a word typed is found among `words`: the best of them, or across them (`claudecode`). */
function best(typed: string, words: string[]): number {
  const one = Math.max(0, ...words.map((w) => literal(typed, w)));
  return one || (typed.length > 3 && !isNumber(typed) && words.join('').includes(typed) ? 2 : 0);
}

/** How well `o` has every word typed, higher being better; null when it's missing one. */
export function findRank(typed: string[], o: Findable, loose = false): number | null {
  const own = findWords(o.text);
  const also = findWords(o.also ?? '');
  let rank = 0;
  let found = false;
  for (const w of typed) {
    const score = Math.max(best(w, own) * 10 + 5, best(w, also) * 10);
    if (score > 5) {
      rank += score;
      found = true;
    } else if (loose && [...own, ...also].some((x) => loosely(w, x))) {
      rank += 5;
      found = true;
    } else if (!(loose && o.unversioned && isVersion(w))) {
      return null;
    }
  }
  return found ? rank : null;
}

/** The sections with what's typed in them, best first, and in each its lines the same way; as
 *  they are with nothing typed. Lines that can't be picked come last. */
export function findIn<T extends FindableLine<T>, S extends { options: T[] }>(sections: S[], filter: string): S[] {
  const typed = findWords(filter);
  if (typed.length === 0) return filter.trim() ? [] : sections;
  const ranked = (loose: boolean) => {
    const found = sections.map((s) => {
      const options = s.options.flatMap((o) => {
        const rank = findRank(typed, o, loose);
        // The words that tell a line's own apart (a level) bring them out of it.
        const all = rank === null ? (o.finer ?? []).map((f) => ({ o: f, rank: findRank(typed, f, loose) })) : [{ o, rank }];
        return all.filter((x): x is { o: T; rank: number } => x.rank !== null).map((x) => ({ o: x.o, rank: x.o.disabled ? 0 : x.rank }));
      });
      options.sort((a, b) => b.rank - a.rank);
      return { s, options };
    });
    return found.filter((x) => x.options.length > 0).sort((a, b) => b.options[0].rank - a.options[0].rank);
  };
  const exact = ranked(false);
  return (exact.length > 0 ? exact : ranked(true)).map(({ s, options }) => ({ ...s, options: options.map((x) => x.o) }));
}
