// Whose rows a list shows: the words its choices go by, the order they stand in, and what their
// tooltips and a screen reader are told, the same over every list that asks (Sessions, PRs, Todo;
// ui/ListBar.tsx `Whose` draws them). A page says which choices it has, its people and its counts,
// never a word of its own for them: `Mine` over one list was `Yours` over the next, and All first
// over one, last over another, while each page wrote its own.
//
// A choice says it as you would, Mine, and where people are named, Me; a sentence speaks to you,
// as the rest of the app does: your own, yours. A heading over the same rows has the choice's word
// (PrsView.tsx `prSections`).

/** What each choice is called. Others is everyone else, on a team of yours or not (who opened a
 *  PR); Team, what your team keeps together, yours or not (its todos). */
export const WHOSE_WORDS = { mine: 'Mine', others: 'Others', team: 'Team', all: 'All' } as const;

export type WhoseId = keyof typeof WHOSE_WORDS;

/** You, in a list of people: who opened a PR, who a team's todo is assigned to. */
export const ME = 'Me';

/** Yours first and everyone's last; teammates, by name, go right after yours. */
const ORDER: readonly WhoseId[] = ['mine', 'others', 'team', 'all'];

/** What a choice's tooltip starts with. */
const SAID: Record<WhoseId, (of: string) => string> = {
  mine: (of) => `Your own ${of}`,
  others: (of) => `Everyone else’s ${of}`,
  team: (of) => `The ${of} your team shares`,
  all: () => 'Yours and everyone else’s',
};

/** What a page says of its list: `W`, the choices it has, and `P`, its people's ids. */
export interface WhoseOffer<W extends WhoseId, P extends string = never> {
  /** What it lists, several of them: `sessions`, `PRs`. */
  of: string;
  /** Which choices it has, whatever order they're written in. */
  who: readonly W[];
  /** Teammates it can be narrowed to, their names by their ids. */
  people?: ReadonlyMap<P, string>;
  /** What the list does with a choice's rows, said after whose they are: `what needs you first`. */
  says?: Partial<Record<W, string>>;
  /** How many of a choice's rows need you. */
  counts?: Partial<Record<W, number>>;
}

export interface WhoseChoice<T extends string> {
  id: T;
  label: string;
  title: string;
  /** Null where there's nothing to count. */
  count: number | null;
}

/** What the control is, for a screen reader. */
export function whoseLabel(of: string): string {
  return `Whose ${of}`;
}

/** A list's choices, worded and in order. Two teammates of one name have some of their ids after
 *  it. */
export function whoseChoices<W extends WhoseId, P extends string = never>({ of, who, people, says, counts }: WhoseOffer<W, P>): WhoseChoice<W | P>[] {
  const kinds = [...who].sort((a, b) => ORDER.indexOf(a) - ORDER.indexOf(b)).map((id): WhoseChoice<W | P> => {
    const count = counts?.[id] || null;
    const more = says?.[id];
    return {
      id,
      label: WHOSE_WORDS[id],
      title: `${SAID[id](of)}${more ? `: ${more}` : ''}${count ? `. ${count} ${count === 1 ? 'needs' : 'need'} you` : ''}`,
      count,
    };
  });
  const names = [...(people?.values() ?? [])];
  const persons = [...(people ?? [])].map(([id, name]): WhoseChoice<W | P> => ({
    id,
    label: names.indexOf(name) === names.lastIndexOf(name) ? name : `${name} · ${id.slice(0, 6)}`,
    title: `${name}’s shared ${of}`,
    count: null,
  }));
  return [...kinds.filter((c) => c.id === 'mine'), ...persons, ...kinds.filter((c) => c.id !== 'mine')];
}
