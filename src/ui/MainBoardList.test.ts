import { describe, expect, it } from 'vitest';
import { glideOf } from './MainBoardList';

const secs = (...heads: [string, string][]) => heads.map(([id, keys]) => ({ id, rows: keys.split('').map((key) => ({ key })) }));
type Secs = ReturnType<typeof secs>;
const prefs = { view: 'sessions', sessionSort: 'status', sessionGroup: 'none', sessionStarted: 'apart', sessionLines: 'one', prSort: 'status', prGroup: 'none', prLines: 'one', prTab: 'mine', todoSort: 'status', todoGroup: 'none', todoLines: 'one' } as const;
const none: Secs = [];
const glide = (sessionSecs: Secs, more: { shut?: string; picked?: string[]; query?: string } = {}) =>
  glideOf({
    prefs,
    lists: { current: 'Northwind', teammates: { picked: more.picked ?? [] }, sessionSecs, sessionRows: sessionSecs.flatMap((s) => (s.id === more.shut ? [] : s.rows)), prSecs: none, prVisible: [], todoSecs: none, todoVisible: [] },
    query: more.query ?? '',
    bayFilter: [],
    facets: {},
    deviceFilter: [],
    cutoff: 0,
  });

describe('what the list’s rows glide by', () => {
  it('has a row that goes to the heading before it as moved, though it passes no other', () => {
    // The longest running ends its turn, and joins the end of Your turn.
    const before = glide(secs(['unread', 'a'], ['working', 'bc']));
    expect(glide(secs(['unread', 'ab'], ['working', 'c'])).order).not.toBe(before.order);
    expect(glide(secs(['unread', 'a'], ['working', 'bc'])).order).toBe(before.order);
  });

  it('has a heading folded as rows that went, in the same list', () => {
    const open = glide(secs(['unread', 'a'], ['working', 'bc']));
    const shut = glide(secs(['unread', 'a'], ['working', 'bc']), { shut: 'working' });
    expect(shut.order).not.toBe(open.order);
    expect(shut.scene).toBe(open.scene);
  });

  it('has a search, or whose sessions are listed, as another list', () => {
    const one = glide(secs(['working', 'ab']));
    expect(glide(secs(['working', 'ab']), { query: 'retry' }).scene).not.toBe(one.scene);
    expect(glide(secs(['working', 'ab']), { picked: ['ana'] }).scene).not.toBe(one.scene);
  });
});
