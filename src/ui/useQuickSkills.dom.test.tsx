// @vitest-environment jsdom
import { act, engine, mountHook, settle } from '../testing/dom';
import { useRef, useState } from 'react';
import { describe, expect, it } from 'vitest';
import { useLatest } from '../latest';
import { repoKey } from '../quick';
import { lane } from '../testing/fixtures';
import type { Lane, Skill } from '../types';
import { REPO } from './pickerOptions';
import { useQuickSkills } from './useQuickSkills';

const skill = (name: string): Skill => ({ name, description: `${name} things`, typed: true, byModel: true, written: { claude: `/${name}`, codex: `$${name}` }, uses: 0, lastUsed: 0 });
const on = (short: string, l: Lane): Lane => ({ ...l, id: `@${short}:${l.id}`, device: { name: short, short, color: 'teal', online: true, lastSeen: null } });

// Two repos on this Mac and on the mini; only api has the skill, and its main checkout takes new
// work, so the skill puts the start on api's repo pick (`repo:` and its key), the same key there.
const site = lane({ id: '/me/site', path: '/me/site', repo: 'site', repoSlug: 'acme/site', origin: 'main' });
const api = lane({ id: '/me/api', path: '/me/api', repo: 'api', repoSlug: 'acme/api', origin: 'main', reuse: 'free' });
const here = [site, api];
const mini = [on('mini', site), on('mini', api)];
const repoOf = (l: Lane) => `${REPO}${repoKey(l)}`;

/** The quick panel's start, as far as the skill's pick goes: what's typed, the machine and the
 *  repo picked, which a move to another machine sets with the machine, as `toDevice` does. */
function usePanel() {
  const [text, setText] = useState('');
  const [laneId, setLaneId] = useState<string | null>(null);
  const [newWorktree, setNewWorktree] = useState(false);
  const [device, setDevice] = useState<string | null>(null);
  const textNow = useLatest(text);
  const input = useRef<HTMLTextAreaElement | null>(null);
  useQuickSkills({ text, textNow, caret: text.length, setCaret: () => {}, setText, input, todoIdsLength: 0, deviceNow: device, listen: false, shown: true, lanes: device ? mini : here, laneId, setLaneId, newWorktree, setNewWorktree, options: null, startOptionsNow: null, setActiveKey: () => {}, setError: () => {} });
  const move = (to: string | null, repo: string | null) => {
    setDevice(to);
    setLaneId(repo);
  };
  return { laneId, setText, setLaneId, move };
}

describe('useQuickSkills', () => {
  it('puts back the repo picked before a skill only on the machine it was picked on', async () => {
    engine.window('quick');
    engine.answer('skills', { folders: [{ folder: api.path, skills: [skill('ship')] }], accounts: [] });
    const h = mountHook(usePanel);
    act(() => h.current.setLaneId(repoOf(site)));
    act(() => h.current.setText('/ship it'));
    await settle();
    expect(h.current.laneId).toBe(repoOf(api));
    // The skill taken out here, the repo picked before it comes back.
    act(() => h.current.setText('ship it'));
    await settle();
    expect(h.current.laneId).toBe(repoOf(site));

    // Again, then the start moved to the mini, which keeps api (machineLoad.ts `repoOnMachine`):
    // the skill's no longer read there, and api, whose key is the same, stays.
    act(() => h.current.setText('/ship it'));
    await settle();
    expect(h.current.laneId).toBe(repoOf(api));
    act(() => h.current.move('mini', repoOf(mini[1])));
    await settle();
    expect(h.current.laneId).toBe(repoOf(api));
  });
});
