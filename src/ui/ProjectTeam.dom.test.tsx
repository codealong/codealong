// @vitest-environment jsdom
import { engine, settle } from '../testing/dom';
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { ProjectSummary, TeamView } from '../types';
import { ProjectTeam, TeamPage, type TeamAsk } from './ProjectTeam';

let cleanup: (() => void) | null = null;
afterEach(() => {
  cleanup?.();
  cleanup = null;
});

const projects = ['Kestrel', 'Northwind'].map((name) => ({ name })) as unknown as ProjectSummary[];
const view = (members = ['me', 'sam']) =>
  ({
    me: 'me', host: 'me', room: 'r', waiting: false, online: true, pending: [], channels: ['general'],
    members: members.map((id) => ({ id, name: id === 'sam' ? 'Sam' : 'Alex', comment: true })),
    active: members.filter((id) => id !== 'me').map((member) => ({ member, presence: { looking: null, typing: false }, feed: { todos: [], worktrees: [] } })),
    messages: [], queued: [], unread: [], localKeys: {}, error: null,
    options: { activity: true, titles: true, conversations: true, helpers: true, todos: false, agentLinks: false },
  }) as unknown as TeamView;

const ASK: TeamAsk = { key: 'team:r:sam:s', project: 'Northwind', text: 'Is your session “Checkout retry” the same work as mine?' };

/** Team in the main window, showing `project`, whose reads of a team are answered as the test says. */
function team(project: string) {
  const reads: { project: string; answer: (v: TeamView | null) => void; fail: (why: string) => void }[] = [];
  engine.answer('team_view', (args: Record<string, unknown>) => new Promise((answer, fail) => reads.push({ project: args.project as string, answer: answer as (v: TeamView | null) => void, fail })));
  const report = vi.fn();
  const asked = vi.fn();
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  const show = (scope: string, ask: TeamAsk | null) =>
    act(() =>
      root.render(
        <ProjectTeam project={scope} projects={projects} shown show={() => {}} personal={() => {}} showPull={() => {}} homeOf={() => undefined} onShow={() => {}} onShowShared={() => {}} onNew={() => {}} report={report} ask={ask} asked={asked}>
          <TeamPage />
        </ProjectTeam>,
      ),
    );
  show(project, null);
  cleanup = () => {
    act(() => root.unmount());
    host.remove();
  };
  return { host, reads, report, asked, show, of: (name: string) => reads.filter((r) => r.project === name) };
}

describe('a message to a teammate asked for from outside Team', () => {
  it('waits for the team of the project it’s in, picked with it, and starts there', async () => {
    const t = team('Kestrel');
    t.of('Kestrel').forEach((r) => r.answer(null));
    await settle();
    // Another project's, as a bot's post under All projects or in the notch can be.
    t.show('Northwind', ASK);
    await settle();
    expect(t.asked).not.toHaveBeenCalled();
    expect(t.report).not.toHaveBeenCalled();
    t.of('Northwind').forEach((r) => r.answer(view()));
    await settle();
    expect(t.asked).toHaveBeenCalledTimes(1);
    expect(t.report).not.toHaveBeenCalled();
    expect(t.host.querySelector('.ca-team-main h2')?.textContent).toBe('Sam');
    expect(t.host.querySelector<HTMLTextAreaElement>('.ca-team-main textarea')?.value).toBe(ASK.text);
    expect(engine.sent('team_change')).toEqual([]);
  });

  it('says so once the team is read and the person isn’t on it, or it can’t be read', async () => {
    const gone = team('Northwind');
    gone.show('Northwind', ASK);
    await settle();
    gone.of('Northwind').forEach((r) => r.answer(view(['me'])));
    await settle();
    expect(gone.report).toHaveBeenCalledWith('This person is no longer on a team here.');
    cleanup?.();
    const broken = team('Northwind');
    broken.show('Northwind', ASK);
    await settle();
    broken.of('Northwind').forEach((r) => r.fail('The keychain is locked.'));
    await settle();
    expect(broken.report).toHaveBeenCalledWith('Couldn’t read Northwind’s team: The keychain is locked.');
    expect(broken.asked).toHaveBeenCalledTimes(1);
  });

  it('doesn’t wait for a team this window never reads', async () => {
    engine.answer('team_counts', () => ({ Kestrel: 0 }));
    const t = team('All projects');
    await settle();
    t.of('Kestrel').forEach((r) => r.answer(null));
    await settle();
    t.show('All projects', ASK);
    await settle();
    expect(t.report).toHaveBeenCalledWith('This person is no longer on a team here.');
  });
});
