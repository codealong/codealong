import { describe, expect, it } from 'vitest';
import { whoseChoices, whoseLabel } from './whose';

const words = (choices: { label: string }[]) => choices.map((c) => c.label).join(' | ');

describe('whoseChoices', () => {
  it('puts yours first and everyone’s last, whatever order a page writes them in', () => {
    expect(words(whoseChoices({ of: 'PRs', who: ['all', 'others', 'mine'] }))).toBe('Mine | Others | All');
    expect(words(whoseChoices({ of: 'todos', who: ['team', 'mine'] }))).toBe('Mine | Team');
    expect(words(whoseChoices({ of: 'sessions', who: ['all', 'mine'], people: new Map([['b', 'Sam'], ['a', 'Maya']]) }))).toBe('Mine | Sam | Maya | All');
  });

  it('tells two teammates of one name apart by their ids', () => {
    const people = new Map([['0123456789', 'Sam'], ['abcdefghij', 'Sam'], ['c', 'Maya']]);
    expect(words(whoseChoices({ of: 'sessions', who: ['mine', 'all'], people }))).toBe('Mine | Sam · 012345 | Sam · abcdef | Maya | All');
  });

  it('says whose they are in one way, then what the page adds and how many need you', () => {
    const titles = (choices: { title: string }[]) => choices.map((c) => c.title);
    expect(titles(whoseChoices({ of: 'todos', who: ['mine', 'team'] }))).toEqual(['Your own todos', 'The todos your team shares']);
    expect(titles(whoseChoices({ of: 'sessions', who: ['mine', 'all'], people: new Map([['b', 'Sam']]) }))).toEqual(['Your own sessions', 'Sam’s shared sessions', 'Yours and everyone else’s']);
    expect(titles(whoseChoices({ of: 'PRs', who: ['mine', 'others', 'all'], says: { all: 'what needs you first' }, counts: { mine: 1, others: 0, all: 2 } }))).toEqual([
      'Your own PRs. 1 needs you',
      'Everyone else’s PRs',
      'Yours and everyone else’s: what needs you first. 2 need you',
    ]);
  });

  it('counts nothing where nothing needs you', () => {
    expect(whoseChoices({ of: 'PRs', who: ['mine', 'others'], counts: { mine: 3, others: 0 } }).map((c) => c.count)).toEqual([3, null]);
  });

  it('is named after what the list holds', () => {
    expect(whoseLabel('sessions')).toBe('Whose sessions');
  });
});
