import { describe, expect, it } from 'vitest';
import type { ProjectCfg } from '../../types';
import { projectOf, type ProjectDraft } from './ProjectsPane';

const draft: ProjectDraft = { original: 'Northwind', name: ' Northwind ', repos: ['github.com/northwind/*'], folders: [], chromeProfile: '', group: '', routingPrompt: '', decisions: '' };

describe('projectOf', () => {
  it("keeps the environment a project's sessions take, which the form doesn't show", () => {
    const was: ProjectCfg = { name: 'Northwind', repos: ['github.com/northwind/*'], folders: [], env: { GOMAXPROCS: '2', NX_PARALLEL: '2' } };
    expect(projectOf({ ...draft, folders: ['~/notes'] }, was)).toEqual({ name: 'Northwind', repos: ['github.com/northwind/*'], folders: ['~/notes'], env: { GOMAXPROCS: '2', NX_PARALLEL: '2' } });
  });

  it('gives a new project, or one without it, none', () => {
    expect(projectOf({ ...draft, original: null }, undefined)).not.toHaveProperty('env');
    expect(projectOf(draft, { name: 'Northwind', repos: [], folders: [], env: {} })).not.toHaveProperty('env');
  });
});
