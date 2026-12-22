// @vitest-environment jsdom
import { expect, it } from 'vitest';
import { act, engine, settle } from '../../testing/dom';
import { createRoot } from 'react-dom/client';
import type { Config } from '../../types';
import { ProjectsPane } from './ProjectsPane';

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
