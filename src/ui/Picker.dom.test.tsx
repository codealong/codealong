// @vitest-environment jsdom
// Options inside options (`PickerOption.inside`), as the repo menu has each repo's worktrees: opened
// with → or the arrow, gone into and out of by the keys, and picked; and the options that stay in
// sight under the list (`PickerSection.apart`).
import { afterEach, describe, expect, it } from 'vitest';
import { act, press } from '../testing/dom';
import { createElement } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { Picker, type PickerOption, type PickerSection } from './Picker';

Element.prototype.scrollIntoView ??= () => {};

const option = (id: string, extra: Partial<PickerOption> = {}): PickerOption => ({ id, text: id, label: id, ...extra });
const SECTIONS: PickerSection[] = [
  {
    key: 'repos',
    options: [
      option('app', { inside: { options: [option('app main'), option('app new')], more: [option('app x'), option('app y')], title: 'Its worktrees (→)' } }),
      option('api', { inside: { options: [option('api main')], more: [option('api x')], title: 'Its worktrees (→)' } }),
      // The one place to start: nothing to open.
      option('notes', { inside: { options: [option('notes main')], more: [], title: 'Its worktrees (→)' } }),
    ],
  },
  { key: 'apart', apart: true, options: [option('chat', { detail: 'In no repo' }), option('folder', { fill: '~/' })] },
];

let root: Root | null = null;
let picked: string[] = [];
afterEach(() => {
  act(() => root?.unmount());
  root = null;
  document.body.replaceChildren();
});

function show({ value = 'app main', opened = null }: { value?: string | null; opened?: string | null } = {}) {
  picked = [];
  root = createRoot(document.body.appendChild(document.createElement('div')));
  act(() => root!.render(createElement(Picker, { sections: SECTIONS, value, opened, placeholder: 'Repo or worktree', onPick: (id: string) => void picked.push(id), onClose: () => void picked.push('closed') })));
}
const q = <E extends Element = HTMLElement>(s: string) => document.querySelector<E>(s);
const titles = (s: string) => Array.from(document.querySelectorAll(`${s} .ca-picker-title`), (o) => o.textContent);
/** The list's lines, the ones inside another after a dash, and the one highlighted. */
const lines = () => Array.from(document.querySelectorAll('.ca-picker-list .ca-picker-opt'), (o) => `${o.classList.contains('is-under') ? '- ' : ''}${o.querySelector('.ca-picker-title')!.textContent}`);
const on = () => titles('.ca-picker-opt.is-on')[0] ?? null;
const keys = (...chords: string[]) => chords.forEach((c) => press(c));
const arrow = (name: string) => Array.from(document.querySelectorAll('.ca-picker-opt')).find((o) => o.querySelector('.ca-picker-title')!.textContent === name)!.querySelector<HTMLElement>('.ca-picker-open')!;
const type = (words: string) =>
  act(() => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(q('.ca-picker-filter'), words);
    q('.ca-picker-filter')!.dispatchEvent(new Event('input', { bubbles: true }));
  });

describe('options inside an option', () => {
  it('stay folded as the menu opens, on the option the one picked is inside', () => {
    show();
    expect([lines(), on(), titles('.is-chosen')]).toEqual([['app', 'api', 'notes'], 'app', ['app']]);
    keys('Enter');
    expect(picked).toEqual(['app']);
  });

  it('open with →, which then goes into them, and ← goes back out and closes them', () => {
    show();
    keys('Right');
    expect([lines(), on(), titles('.is-chosen')]).toEqual([['app', '- app main', '- app new', '- 2 more', 'api', 'notes'], 'app', ['app', 'app main']]);
    keys('Right', 'Down');
    expect(on()).toBe('app new');
    keys('Left');
    expect(on()).toBe('app');
    keys('Left');
    expect([lines(), on()]).toEqual([['app', 'api', 'notes'], 'app']);
    keys('Right', 'Down', 'Down', 'Enter');
    expect(picked).toEqual(['app new']);
  });

  it('open from the start where the menu asks, on the one picked', () => {
    show({ value: 'app new', opened: 'app' });
    expect([lines().length, on()]).toEqual([6, 'app new']);
  });

  it('have the ones seldom picked behind a row that says how many, unless it’s one, or the one picked', () => {
    show({ opened: 'app' });
    keys('Down', 'Down', 'Enter');
    expect([lines().slice(0, 5), on(), picked]).toEqual([['app', '- app main', '- app new', '- app x', '- app y'], 'app x', []]);
    act(() => root!.unmount());
    show({ value: 'app y', opened: 'app' });
    expect([lines().slice(3, 5), on()]).toEqual([['- app x', '- app y'], 'app y']);
    keys('Down', 'Right');
    expect(lines().slice(-4)).toEqual(['api', '- api main', '- api x', 'notes']);
  });

  it('open and close with the arrow, which picks nothing, and there’s none where there’s only one', () => {
    show();
    act(() => arrow('api').click());
    expect([lines(), on(), picked]).toEqual([['app', 'api', '- api main', '- api x', 'notes'], 'api', []]);
    act(() => arrow('api').click());
    expect(lines()).toEqual(['app', 'api', 'notes']);
    expect([arrow('api').title, arrow('notes').title, arrow('notes').childElementCount]).toEqual(['Its worktrees (→)', '', 0]);
    act(() => arrow('notes').click());
    expect(picked).toEqual(['notes']);
  });
});

describe('options apart', () => {
  it('stay in sight under the list, the arrows going on to them, until something’s typed', () => {
    show({ value: 'notes main' });
    expect([titles('.ca-picker-apart'), q('.ca-picker-apart .ca-picker-opt')!.title, on()]).toEqual([['chat', 'folder'], 'In no repo', 'notes']);
    keys('Down', 'Enter');
    expect([on(), picked]).toEqual(['chat', ['chat']]);
    type('ch');
    expect([q('.ca-picker-apart'), lines()]).toEqual([null, ['chat']]);
  });

  it('can fill the filter, to go on typing from', () => {
    show();
    act(() => Array.from(document.querySelectorAll<HTMLElement>('.ca-picker-apart .ca-picker-opt'))[1].click());
    expect([q<HTMLInputElement>('.ca-picker-filter')!.value, picked]).toEqual(['~/', []]);
  });
});
