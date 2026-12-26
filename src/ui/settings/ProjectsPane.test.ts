import { describe, expect, it } from 'vitest';
import type { ProjectCfg } from '../../types';
import { projectOf, type ProjectDraft } from './ProjectsPane';

const draft: ProjectDraft = { original: 'Northwind', name: ' Northwind ', repos: ['github.com/northwind/*'], folders: [], chromeProfile: '', group: '', defaultBot: '', routingPrompt: '', decisions: '', archiveTarget: '' };

describe('projectOf', () => {
  it('saves the chosen icon and restores automatic icons when cleared', () => {
    const icon = { picture: '0123456789abcdef.png', monochrome: true };
    const saved = projectOf({ ...draft, icon }, undefined);
    expect(saved.icon).toEqual(icon);
    expect(projectOf({ ...draft, icon: null }, saved)).not.toHaveProperty('icon');
  });

  it("keeps the environment a project's sessions take, which the form doesn't show", () => {
    const was: ProjectCfg = { name: 'Northwind', repos: ['github.com/northwind/*'], folders: [], env: { GOMAXPROCS: '2', NX_PARALLEL: '2' } };
    expect(projectOf({ ...draft, folders: ['~/notes'] }, was)).toEqual({ name: 'Northwind', repos: ['github.com/northwind/*'], folders: ['~/notes'], env: { GOMAXPROCS: '2', NX_PARALLEL: '2' } });
  });

  it('gives a new project, or one without it, none', () => {
    expect(projectOf({ ...draft, original: null }, undefined)).not.toHaveProperty('env');
    expect(projectOf(draft, { name: 'Northwind', repos: [], folders: [], env: {} })).not.toHaveProperty('env');
  });

  it('preserves advanced per-project archive filters when updating the target and clears archive when off', () => {
    const was: ProjectCfg = {
      name: 'Northwind',
      repos: ['github.com/northwind/*'],
      folders: [],
      archive: { target: 'r2', exclude_repos: ['github.com/northwind/private'], include_boundary: false },
    };
    expect(projectOf({ ...draft, archiveTarget: 'gcs-backup' }, was).archive).toEqual({
      target: 'gcs-backup',
      exclude_repos: ['github.com/northwind/private'],
      include_boundary: false,
    });
    expect(projectOf({ ...draft, archiveTarget: '' }, was)).not.toHaveProperty('archive');
  });
});
