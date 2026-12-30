// @vitest-environment jsdom
import { expect, it } from 'vitest';
import { act, engine, settle } from '../../testing/dom';
import { createRoot } from 'react-dom/client';
import type { BotItem, Config } from '../../types';
import { ProjectsPane } from './ProjectsPane';

it('selects, displays, preserves offline ids, and clears a project default bot', async () => {
  const node = document.body.appendChild(document.createElement('div'));
  const root = createRoot(node);
  const saved: Config[] = [];
  const bots = [{ id: '@mini:b-coord', name: 'Coordinator', archivedAt: null }] as unknown as BotItem[];
  const first = { projects: [{ name: 'Northwind', folders: [], repos: [], default_bot: 'b-offline' }], decisions: { models: [] } } as unknown as Config;
  const render = (cfg: Config) => act(() => root.render(
    <ProjectsPane cfg={cfg} lanes={[]} chromeProfiles={[]} bots={bots} disabled={false} adding={false} onSave={async (next) => { saved.push(next); return true; }} />,
  ));
  const click = (label: string) => act(() => [...node.querySelectorAll('button')].find((b) => b.textContent === label)!.click());
  try {
    render(first);
    expect(node.textContent).toContain('Default bot');
    expect(node.textContent).toContain('b-offline (offline or missing)');
    click('Edit');
    // Saving without changing Default bot preserves the offline bare id.
    click('Save');
    await settle();
    expect(saved[0].projects[0].default_bot).toBe('b-offline');

    // Picking a linked bot stores its bare id (`b-coord`).
    render(saved[0]);
    click('Edit');
    const selects = [...node.querySelectorAll('select')];
    const botSelect = selects.find((s) => [...s.options].some((o) => o.value === 'b-coord'))!;
    act(() => {
      botSelect.value = 'b-coord';
      botSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    click('Save');
    await settle();
    expect(saved[1].projects[0].default_bot).toBe('b-coord');
    render(saved[1]);
    expect(node.textContent).toContain('Coordinator');
  } finally {
    act(() => root.unmount());
    node.remove();
  }
});

it('previews a chosen project picture, saves the text color choice and lets the user go back to automatic', async () => {
  const node = document.body.appendChild(document.createElement('div'));
  const root = createRoot(node);
  const saved: Config[] = [];
  const first = { projects: [{ name: 'Northwind', folders: [], repos: [] }], decisions: { models: [] } } as unknown as Config;
  const render = (cfg: Config) => act(() => root.render(
    <ProjectsPane cfg={cfg} lanes={[]} chromeProfiles={[]} disabled={false} adding={false} onSave={async (next) => { saved.push(next); return true; }} />,
  ));
  const click = (label: string) => act(() => [...node.querySelectorAll('button')].find((b) => b.textContent === label)!.click());
  const pick = async () => {
    const input = node.querySelector<HTMLInputElement>('input[type=file]')!;
    Object.defineProperty(input, 'files', { configurable: true, value: [{ arrayBuffer: async () => new ArrayBuffer(4) }] });
    act(() => { input.dispatchEvent(new Event('change', { bubbles: true })); });
    await settle();
  };
  try {
    render(first);
    click('Edit');
    engine.answer('save_project_picture', '0123456789abcdef.png');
    await pick();
    expect(node.querySelector('img.ca-projicon')?.getAttribute('src')).toContain('0123456789abcdef.png');
    act(() => node.querySelector<HTMLInputElement>('input[type=checkbox]')!.click());
    expect(node.querySelector('.is-monochrome')).not.toBeNull();
    expect(saved).toHaveLength(0);
    click('Save');
    await settle();
    expect(saved[0].projects[0].icon).toEqual({ picture: '0123456789abcdef.png', monochrome: true });

    render(saved[0]);
    click('Edit');
    engine.answer('save_project_picture', () => { throw new Error('Invalid picture'); });
    await pick();
    expect(node.querySelector('[role=alert]')?.textContent).toContain('Invalid picture');
    expect(node.querySelector('.is-monochrome')).not.toBeNull();
    click('Use default');
    click('Save');
    await settle();
    expect(saved[1].projects[0]).not.toHaveProperty('icon');
  } finally {
    act(() => root.unmount());
    node.remove();
  }
});

it('updates boundary share_teams when a project is renamed or removed', async () => {
  const node = document.body.appendChild(document.createElement('div'));
  const root = createRoot(node);
  const saved: Config[] = [];
  const first = {
    projects: [
      { name: 'Northwind', folders: [], repos: [] },
      { name: 'Atlas', folders: [], repos: [] },
    ],
    boundaries: [
      { name: 'work', accounts: ['claude-work'], require_commercial: true, share_teams: ['Northwind', 'Atlas'] },
      { name: 'solo', accounts: ['codex-work'], require_commercial: true, share_teams: ['Northwind'] },
    ],
    decisions: { models: [] },
  } as unknown as Config;
  const render = (cfg: Config) => act(() => root.render(
    <ProjectsPane cfg={cfg} lanes={[]} chromeProfiles={[]} disabled={false} adding={false} onSave={async (next) => { saved.push(next); return true; }} />,
  ));
  const click = (label: string, within: ParentNode = node) =>
    act(() => [...within.querySelectorAll('button')].find((b) => b.textContent === label)!.click());
  const setInput = (input: HTMLInputElement, value: string) => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(input, value);
    act(() => { input.dispatchEvent(new Event('input', { bubbles: true })); });
  };
  try {
    render(first);
    click('Edit', node.querySelectorAll('.ca-ucard')[0]);
    const nameInput = node.querySelector<HTMLInputElement>('form input')!;
    setInput(nameInput, 'Spruce');
    click('Save');
    await settle();

    expect(saved[0].projects[0].name).toBe('Spruce');
    expect(saved[0].boundaries?.map((b) => b.share_teams)).toEqual([['Spruce', 'Atlas'], ['Spruce']]);

    render(saved[0]);
    click('Remove', node.querySelectorAll('.ca-ucard')[0]);
    click('Remove', node.querySelector('[role=alert]')!);
    await settle();

    expect(saved[1].projects.map((p) => p.name)).toEqual(['Atlas']);
    expect(saved[1].boundaries?.[0].share_teams).toEqual(['Atlas']);
    expect(saved[1].boundaries?.[1]).not.toHaveProperty('share_teams');
  } finally {
    act(() => root.unmount());
    node.remove();
  }
});
