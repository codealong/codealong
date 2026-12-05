import { describe, expect, it } from 'vitest';
import { compassTitle, foldQuietRuns, freeScopes, isScheduleStart, leadRows, orchestrates, orchestratorFor, orchestratorOn, orchestratorsIn } from './orchestrators';
import { ALL_PROJECTS } from './quick';
import { lane, session } from './testing/fixtures';
import type { ScheduleItem, TranscriptItem } from './types';

const chats = lane({ id: '/chats', project: 'Elsewhere' });
const row = (key: string, project?: string, archived = false) => ({ lane: chats, session: session({ key, archived, orchestrator: { schedule: key, project } }) });

describe('orchestrators', () => {
  it('leads a project with its own, and All projects with every one, All projects’ first', () => {
    const rows = [row('web', 'Web'), row('all'), row('docs', 'Docs'), { lane: chats, session: session({ key: 'plain' }) }];
    expect(orchestratorsIn(rows, 'web').map((r) => r.session.key)).toEqual(['web']);
    expect(orchestratorsIn(rows, 'Atlas')).toEqual([]);
    expect(orchestratorsIn(rows, ALL_PROJECTS).map((r) => r.session.key)).toEqual(['all', 'docs', 'web']);
    // One that's archived (turned off, or started afresh) leads nothing.
    expect(orchestratorsIn([row('web', 'Web', true)], 'Web')).toEqual([]);
  });

  it('lists an orchestrator’s bot’s session once: as its bot’s where the view lists the bot, else for its project', () => {
    const bot = { id: 'b-web', slug: 'web-orchestrator', name: 'Web orchestrator', n: 1, current: true, paused: false };
    const web = { lane: chats, session: session({ key: 'web', orchestrator: { schedule: 's-web', project: 'Web' }, bot }) };
    const rows = [web, row('docs', 'Docs')];
    // All projects lists every bot, its session among them (`botRows`).
    expect(leadRows([web], rows, [{ id: 'b-web' }], ALL_PROJECTS).map((r) => r.session.key)).toEqual(['web', 'docs']);
    // Its project's view lists no bot of no project: its session leads as the orchestrator's.
    expect(leadRows([], rows, [], 'Web').map((r) => r.session.key)).toEqual(['web']);
  });

  it('is offered for All projects and your projects, not Elsewhere', () => {
    const projects = [{ name: 'Atlas' }, { name: 'Elsewhere' }];
    expect(orchestrates(ALL_PROJECTS, projects)).toBe(true);
    expect(orchestrates('Atlas', projects)).toBe(true);
    expect(orchestrates('Elsewhere', projects)).toBe(false);
  });

  it('offers under All projects every scope with none running, and under a project that one', () => {
    const projects = [{ name: 'Atlas' }, { name: 'Kestrel' }, { name: 'Elsewhere' }];
    const item = (id: string, project?: string, paused = false) => ({ id, paused, orchestrates: { project } }) as unknown as ScheduleItem;
    expect(freeScopes(ALL_PROJECTS, projects, [])).toEqual([null, 'Atlas', 'Kestrel']);
    // All projects’ running, and Atlas’s: Kestrel is still free, from All projects too.
    const running = [item('all'), item('atlas', 'Atlas')];
    expect(freeScopes(ALL_PROJECTS, projects, running)).toEqual(['Kestrel']);
    expect(freeScopes('Atlas', projects, running)).toEqual([]);
    expect(freeScopes('Kestrel', projects, running)).toEqual(['Kestrel']);
    // One turned off is free again.
    expect(freeScopes('Atlas', projects, [item('atlas', 'Atlas', true)])).toEqual(['Atlas']);
    expect(freeScopes('Elsewhere', projects, [])).toEqual([]);
    expect(compassTitle(['Kestrel'])).toMatch(/^Start an orchestrator for Kestrel:/);
    expect(compassTitle([null])).toMatch(/^Start an orchestrator for All projects:/);
    expect(compassTitle([null, 'Kestrel'])).toMatch(/^Start an orchestrator for All projects or one of your projects:/);
    // All projects' running already, it isn't offered.
    expect(compassTitle(['Atlas', 'Kestrel'])).toMatch(/^Start an orchestrator for one of your projects:/);
  });

  it('finds a scope’s orchestrator and whether it runs', () => {
    const item = (id: string, project?: string, paused = false) => ({ id, paused, orchestrates: { project } }) as unknown as ScheduleItem;
    const items = [item('web', 'Web', true), item('all')];
    expect(orchestratorFor(items, 'web')?.id).toBe('web');
    expect(orchestratorFor(items, null)?.id).toBe('all');
    expect(orchestratorFor(items, 'Docs')).toBeUndefined();
    expect(orchestratorOn(orchestratorFor(items, 'Web'))).toBe(false);
    expect(orchestratorOn(orchestratorFor(items, null))).toBe(true);
    // One whose bot's schedules are paused is off too (orchestrate.rs `on_in`).
    expect(orchestratorOn({ ...orchestratorFor(items, null)!, botPaused: true })).toBe(false);
  });

  it('folds the runs that found nothing into a line, and leaves the ones that told you something', () => {
    let n = 0;
    const item = (kind: TranscriptItem['kind'], text = '', extra: Partial<TranscriptItem> = {}): TranscriptItem => ({ at: n * 1000, kind, text, failed: false, cursor: 1, n: n++, ...extra });
    const tick = () => item('codealong', 'You’re Codealong’s orchestrator…');
    const quiet = () => [tick(), item('tool', 'codealong changes'), item('result'), item('agent', '—')];
    const told = [tick(), item('tool', 'codealong changes'), item('agent', 'Two sessions now work in one worktree.')];
    const items = [item('you', 'Keep watch'), item('agent', 'On it.'), ...quiet(), ...quiet(), ...told, ...quiet()];
    const folded = foldQuietRuns(items, true);
    expect(folded.map((x) => [x.kind, x.text])).toEqual([
      ['you', 'Keep watch'],
      ['agent', 'On it.'],
      ['note', 'Looked 2 times: nothing new'],
      ...told.map((x) => [x.kind, x.text]),
      ['note', 'Looked: nothing new'],
    ]);
    // Each line keeps the place of the run it starts with, so it has a key of its own.
    expect(folded[2].n).toBe(items[2].n);
    // A run still going, its last step a call, stays.
    const going = [tick(), item('agent', '—'), item('tool', 'codealong changes')];
    expect(foldQuietRuns(going, true)).toEqual(going);
    // What came before the page's first message from Codealong stays too.
    const cut = [item('tool', 'codealong changes'), item('agent', '—')];
    expect(foldQuietRuns(cut, false)).toEqual(cut);
    // A fresh session's first run, its prompt recorded as yours, folds as the others do, whatever
    // words its schedule tells it first; only where the page begins with it.
    const first = item('you', 'Keep an eye on the release.\n\nThis comes from the schedule “Orchestrator”: run for a PR. Its notes are in /n.md: read them first.');
    expect(isScheduleStart(first)).toBe(true);
    expect(isScheduleStart(tick())).toBe(false);
    expect(isScheduleStart(item('you', 'Keep watch'))).toBe(false);
    expect(foldQuietRuns([first, item('agent', '—')], true).map((x) => x.text)).toEqual(['Looked: nothing new']);
    expect(foldQuietRuns([first, item('agent', '—')], false)).toHaveLength(2);
    // A prompt that is yours doesn't, even one that ends quoting Codealong's line.
    const yours = [tick(), item('agent', '—'), item('you', 'Anything new?'), item('agent', '—')];
    expect(foldQuietRuns(yours, true).slice(1)).toEqual(yours.slice(2));
    const quoting = [tick(), item('agent', '—'), item('you', 'Why did it say this?\n\nThis comes from the schedule “Orchestrator”: run for a PR.'), item('agent', '—')];
    expect(foldQuietRuns(quoting, true).slice(1)).toEqual(quoting.slice(2));
    // A run that asked you something keeps it in view, with your answers.
    const asked = [tick(), item('tool', 'AskUserQuestion', { questions: [{ question: 'Merge it?', header: 'Merge', options: [], multiSelect: false }] }), item('result', '', { answers: { 'Merge it?': ['No'] } }), item('agent', '—')];
    expect(foldQuietRuns(asked, true)).toEqual(asked);
  });
});
