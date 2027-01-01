import { afterEach, describe, expect, it } from 'vitest';
import { renderToStaticMarkup } from 'react-dom/server';
import { setPlatform } from '../platform';
import { ALL_PROJECTS, CHATS, repoChoices, repoWorktrees, type RepoChoice } from '../quick';
import * as fx from '../testing/fixtures';
import type { Lane, Load } from '../types';
import { filterWords, matches, type PickerInside, type PickerOption } from './Picker';
import { HERE, machineMenu, NEW_WORKTREE, newWorktreeOption, projectMenu, REPO, repoMenu, repoSections, treeAt, worktreeOption, worktreesInside } from './pickerOptions';

afterEach(() => setPlatform(null));

const lane = (id: string, extra: Partial<Lane> = {}): Lane => fx.lane({ id, sessions: [], branch: id, lastActivity: 0, ...extra });

/** A repo's places to start, as QuickBar.tsx has them, with a new worktree to ask for. */
const inside = (r: RepoChoice, pinned: string[] = []) => worktreesInside(repoWorktrees(r.lanes, pinned), newWorktreeOption(r, '', null));
/** What a line says: its name, whatever it's made of, and what's at its end. */
const words = (o: PickerOption) => [typeof o.label === 'string' ? o.label : renderToStaticMarkup(o.label as React.ReactElement).replace(/<[^>]+>/g, ''), o.detail];

describe('repoSections', () => {
  it('keeps repoChoices’ order across projects, each with its project there', () => {
    // A and C have pinned worktrees; B is A's project's, and the latest.
    const repos = repoChoices([lane('a', { repo: 'a', project: 'Acme' }), lane('b', { repo: 'b', project: 'Acme', lastActivity: 9 }), lane('c', { repo: 'c', project: 'Globex' })], ['a', 'c']);
    const [section] = repoSections(repos, [], inside);
    expect(section.options.map(words)).toEqual([['a', 'Acme'], ['c', 'Globex'], ['b', 'Acme']]);
    expect(section.options[0].id).toBe(`${REPO}${repos[0].key}`);
    // In one project, the repo's name alone.
    expect(repoSections(repoChoices([lane('a', { repo: 'a' })], []), [], inside)[0].options.map(words)).toEqual([['a', undefined]]);
  });

  it('leads each repo with its project’s picture, and a folder where it has none', () => {
    const repos = repoChoices([lane('a', { repo: 'a', project: 'Acme' }), lane('c', { repo: 'c', project: 'Globex' })], ['a', 'c']);
    const icons = new Map([['Acme', 'data:image/png;base64,acme']]);
    const leads = (s: ReturnType<typeof repoSections>) => s.flatMap((x) => x.options.map((o) => renderToStaticMarkup(o.lead as React.ReactElement).includes('acme')));
    expect(leads(repoSections(repos, [], inside, icons))).toEqual([true, false]);
    // The other projects' too.
    expect(leads(repoSections([repos[1]], [repos[0]], inside, icons))).toEqual([false, true]);
  });

  it('lists the other projects’ repos after the panel’s own, folded away unless it has none', () => {
    const own = repoChoices([lane('a', { repo: 'a', project: 'Acme' })], []);
    const others = repoChoices([lane('c', { repo: 'c', project: 'Globex' })], []);
    const listed = (s: ReturnType<typeof repoSections>) => s.map((x) => [x.options.map(words), !!x.folded]);
    expect(listed(repoSections(own, others, inside))).toEqual([[[['a', undefined]], false], [[['c', 'Globex']], true]]);
    // As on General chat.
    expect(listed(repoSections([], others, inside))).toEqual([[[], false], [[['c', 'Globex']], false]]);
  });
});

describe('repoMenu', () => {
  const own = lane('a', { repo: 'a', project: 'Acme', origin: 'main', callsign: 'a', branch: 'main' });
  const fix = lane('a-fix', { repo: 'a', project: 'Acme', callsign: 'a-fix', branch: 'a-fix' });
  const other = lane('w', { repo: 'c', project: 'Globex', branch: 'me/login', callsign: 'fix-login' });
  const menu = (typed: string, at: string | null = 'a', tree: string | null = null) => {
    const [repos, elsewhere] = [repoChoices([own, fix], []), repoChoices([other], [])];
    return repoMenu({ typed, chat: lane('chats'), folderStart: '~/', repos, elsewhere, at: [...repos, ...elsewhere].find((r) => r.repo === at) ?? null, tree, current: 'Acme', inside });
  };
  /** What the menu lists for what's typed, as Picker.tsx filters it. */
  const found = (typed: string, at?: string) => menu(typed, at).flatMap((s) => s.options).filter((o) => matches(o, filterWords(typed))).map(words);

  it('lists the repos, with a chat and another folder in sight under them', () => {
    expect(menu('').map((s) => [s.options.map((o) => words(o)[0]), !!s.apart])).toEqual([[['a'], false], [['c'], false], [['General chat', 'Another folder…'], true]]);
  });

  it('says the worktree a session starts in after its repo, main too, and no other repo’s', () => {
    const repos = (at: string, tree: string) => menu('', at, tree).filter((s) => !s.apart).flatMap((s) => s.options).map(words);
    expect(repos('a', 'main')).toEqual([['a / main', undefined], ['c', 'Globex']]);
    expect(repos('c', 'fix-login')).toEqual([['a', undefined], ['c / fix-login', 'Globex']]);
    // It's found as the repo it is, once.
    expect(menu('acme', 'a', 'main').flatMap((s) => s.options).filter((o) => matches(o, ['acme'])).map(words)).toEqual([['a / main', undefined]]);
  });

  it('finds a repo by its name or its project’s, without a line for each of its worktrees', () => {
    expect(found('a')[0]).toEqual(['a', undefined]);
    expect(found('globex')).toEqual([['c', 'Globex']]);
    expect(found('acme')).toEqual([['a', undefined]]);
  });

  it('finds a worktree of any project’s by its name or branch, each after its repo', () => {
    expect(found('login')).toEqual([['c / fix-login', 'me/login']]);
    expect(found('fix')).toEqual([['a / a-fix', undefined], ['c / fix-login', 'me/login']]);
    expect(found('acme main')).toEqual([['a / main', undefined]]);
  });

  it('finds a new worktree in the repo it starts in, and in another by that repo’s name with it', () => {
    expect(found('new wor')).toEqual([['a / new worktree', undefined]]);
    expect(found('new wor', 'c')).toEqual([['c / new worktree', 'Globex']]);
    expect(found('globex new')).toEqual([['c / new worktree', 'Globex']]);
  });
});

describe('worktreeOption', () => {
  it('names the main checkout main, with what a reusable worktree holds and its branch where that’s another name', () => {
    expect(words(worktreeOption(lane('/r/atlas', { origin: 'main', callsign: 'atlas', branch: 'main', reuse: 'open' })))).toEqual(['main', 'Work under way']);
    expect(words(worktreeOption(lane('/r/atlas', { origin: 'main', callsign: 'atlas', branch: 'release' })))).toEqual(['main', 'release']);
    expect(words(worktreeOption(lane('/r/atlas-2', { callsign: 'atlas-2', branch: 'atlas-2', reuse: 'free' })))).toEqual(['atlas-2', 'Ready for new work']);
    expect(words(worktreeOption(lane('/r/fix', { callsign: 'fix', branch: 'fix-login' })))).toEqual(['fix', 'fix-login']);
  });
});

describe('treeAt', () => {
  it('names the worktree a session starts in: main, its own name, a new one, or none in a repo that’s one folder', () => {
    const main = lane('/r/atlas', { repo: 'atlas', origin: 'main', callsign: 'atlas' });
    const folder = lane('/r/notes', { repo: 'notes', origin: 'folder', callsign: 'notes' });
    expect([treeAt(main, false), treeAt(lane('/r/fix', { repo: 'atlas', callsign: 'fix' }), false), treeAt(main, true), treeAt(folder, false)]).toEqual(['main', 'fix', 'new worktree', null]);
  });
});

describe('worktreesInside', () => {
  const main = lane('/r/atlas', { origin: 'main', callsign: 'atlas', branch: 'main' });
  const free = lane('/r/atlas-2', { reuse: 'free', lastActivity: 3 });
  const pinned = lane('/r/atlas-pin', { lastActivity: 2 });
  const busy = lane('/r/atlas-busy', { reuse: 'open', lastActivity: 1 });
  const other = lane('/r/atlas-other');
  const inRepo = repoWorktrees([main, free, pinned, busy, other], [pinned.id]);
  const repo = { key: 'atlas', repo: 'atlas', project: 'Atlas' };
  const ids = (x: PickerInside) => [x.options, x.more].map((list) => list.map((o) => o.id));

  it('lists the main checkout, then New worktree, then the ones ready and pinned, with the rest behind more', () => {
    expect(ids(worktreesInside(inRepo, newWorktreeOption(repo, '', null)))).toEqual([
      [main.id, `${NEW_WORKTREE}atlas`, free.id, pinned.id],
      [busy.id, other.id],
    ]);
  });

  it('has no New worktree line where none can be asked for, and says why where one can’t be made', () => {
    expect(ids(worktreesInside(inRepo, null))[0]).toEqual([main.id, free.id, pinned.id]);
    expect(newWorktreeOption(repo, 'How', 'Codex can’t make one')).toMatchObject({ label: 'New worktree', detail: 'Codex can’t make one', title: 'How', disabled: true });
    expect(newWorktreeOption(repo, 'How', null)).toMatchObject({ detail: undefined, disabled: false });
  });
});

describe('projectMenu', () => {
  const projects = [
    { name: 'Northwind', lanes: 2, repos: [] },
    { name: 'Atlas', lanes: 1, repos: [] },
  ];
  const counts = { Northwind: { needs: 2, unread: 1 }, [ALL_PROJECTS]: { needs: 2, unread: 1 } };
  /** What a line shows after its name, as text: what waits there, then its key. */
  const trail = (o: { trail?: unknown }) => renderToStaticMarkup(o.trail as never).replace(/<svg.*?<\/svg>/g, '').replace(/<[^>]+>/g, ' ').replace(/\s+/g, ' ').trim();

  it('lists the projects, then All projects and General chat set apart, General chat found by what it’s for', () => {
    const [mine, apart] = projectMenu(projects, counts, 'Alt+Cmd+/');
    expect(mine.options.map((o) => [o.id, o.label, o.detail])).toEqual([
      ['Northwind', 'Northwind', undefined],
      ['Atlas', 'Atlas', undefined],
    ]);
    expect(apart.head).toBeTruthy();
    expect(apart.options.map((o) => [o.id, o.label, o.detail])).toEqual([
      [ALL_PROJECTS, 'All projects', undefined],
      [CHATS, 'General chat', 'A question for none of your repos'],
    ]);
    expect(apart.options[1].text).toBe('General chat question no project no repo');
  });

  it('says what waits on you in each and the key that goes to it, as the platform has it', () => {
    const said = () => projectMenu(projects, counts, 'Alt+Cmd+/').flatMap((s) => s.options.map(trail));
    setPlatform('mac');
    expect(said()).toEqual(['2 1 ⌥⌘1', '⌥⌘2', '2 1 ⌥⌘0', '⌥⌘/']);
    setPlatform('linux');
    // ⌥⌘ and a digit is Alt and the digit there (platform.ts `LINUX`), and a global shortcut's ⌘ is Super.
    expect(said()).toEqual(['2 1 Alt+1', 'Alt+2', '2 1 Alt+0', 'Alt+Super+/']);
  });

  it('gives General chat no key while its shortcut isn’t set, and a tenth project none', () => {
    const many = Array.from({ length: 10 }, (_, i) => ({ name: `P${i + 1}`, lanes: 1, repos: [] }));
    setPlatform('mac');
    const [mine, apart] = projectMenu(many, {}, null);
    expect([trail(mine.options[8]), trail(mine.options[9]), trail(apart.options[1])]).toEqual(['⌥⌘9', '', '']);
  });
});

describe('machineMenu', () => {
  const MINI = 'a1b2c3d4e5';
  const STUDIO = 'f6e7d8c9b0';
  const here = [lane('/r/northwind/app', { project: 'Northwind' }), lane('/r/northwind/api', { project: 'Northwind' }), lane('/r/atlas/site', { project: 'Atlas' }), lane('/r/chats', { project: 'Elsewhere', startsChats: true, chats: true })];
  const there = [lane(`@${MINI}:/r/northwind/app`, { project: 'Northwind' }), lane(`@${MINI}:/r/atlas/site`, { project: 'Atlas' }), lane(`@${STUDIO}:/r/northwind/app`, { project: 'Northwind' })];
  const mini = fx.deviceView({ short: MINI, name: 'Mac mini', online: true, remoteControl: true });
  const studio = fx.deviceView({ short: STUDIO, name: 'Mac Studio', online: false, lastSeen: null });
  const devices = fx.devicesView({ devices: [mini, studio], lanes: there });
  const lines = (current: string, macs = [mini, studio]) => machineMenu(devices, macs, here, null, current, fx.NOW)[0].options.map((o) => [o.id, o.label, o.detail, !!o.disabled]);

  it('lists this machine first, then the others, each with its worktrees in the project picked', () => {
    expect(lines('Northwind')).toEqual([
      [HERE, 'MacBook Pro', 'This machine · 2 worktrees in Northwind', false],
      [MINI, 'Mac mini', '1 worktree in Northwind', false],
      [STUDIO, 'Mac Studio', 'Away', true],
    ]);
  });

  it('counts every project’s worktrees on All projects and on General chat, whose chats are in none', () => {
    expect(lines(ALL_PROJECTS).map((l) => l[2])).toEqual(['This machine · 3 worktrees', '2 worktrees', 'Away']);
    expect(lines(CHATS).map((l) => l[2])).toEqual(['This machine · 3 worktrees', '2 worktrees', 'Away']);
  });

  it('says why a session can’t start on a machine now, which can’t be picked', () => {
    const closed = fx.deviceView({ short: MINI, name: 'Mac mini', online: true, remoteControl: false });
    const [, line] = machineMenu(devices, [closed], here, null, 'Northwind', fx.NOW)[0].options;
    expect([line.detail, line.disabled, line.title]).toEqual(['Remote control is off there', true, 'Remote control is off on Mac mini; turn it on there in Settings › Devices to start sessions from here.']);
  });

  it('calls this machine This machine until it has a name, and says how busy each is where that’s known', () => {
    const busy: Load = { level: 'busy', perCpu: 1.2, cpus: 10, memoryFree: 30, memoryShort: false };
    const unnamed = fx.devicesView({ me: { ...devices.me, name: '' }, devices: [{ ...mini, load: busy }, { ...studio, load: busy }], lanes: there });
    const options = machineMenu(unnamed, unnamed.devices, here, busy, 'Northwind', fx.NOW)[0].options;
    expect([options[0].label, options[0].text]).toEqual(['This machine', 'This machine this machine this mac']);
    // A machine that's away doesn't say how busy it was.
    expect(options.map((o) => !!o.trail)).toEqual([true, true, false]);
    expect(machineMenu(devices, [mini], here, null, 'Northwind', fx.NOW)[0].options.map((o) => !!o.trail)).toEqual([false, false]);
  });
});
