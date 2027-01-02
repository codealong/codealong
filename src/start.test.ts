import { describe, expect, it, vi } from 'vitest';
import { resetsPhrase } from './format';
import {
  accountFor,
  accountHeadWords,
  agentChipWords,
  AUTO,
  agentId,
  agentOptions,
  agentOptionWords,
  autoGroupIn,
  autoOptionWords,
  autoPick,
  autoPicksIn,
  autoPicksThere,
  autoWhy,
  choices,
  defaultEffortForModel,
  effortDefaultLabel,
  effortDefaultTitle,
  effortLabel,
  effortNote,
  effortPhrase,
  effortsForModel,
  groupOptionWords,
  initialChoice,
  keepPlaceFor,
  keptAt,
  metersFor,
  modelFamily,
  modelName,
  modelWords,
  nearestEffort,
  nobodyWhy,
  newWorktreeTitle,
  onCommandLine,
  onModelWords,
  OWN_EFFORT,
  parseAgent,
  pickedBy,
  pickFromGroup,
  placeNote,
  placeStep,
  placesFor,
  placeTakesModel,
  resumeAccount,
  resumeChoice,
  farAccount,
  goesOnInMode,
  resumedAs,
  resumedIn,
  resumeMode,
  resumeIn,
  resumeWords,
  rememberResumed,
  settledPlace,
  startChoice,
  startHappens,
  startingLabel,
  startsOnFirstSend,
  startTitleWords,
  startWhereWords,
  stoppedGroup,
  takesModel,
  withGroupRenamed,
  withLists,
  withChosen,
  withResumePlace,
  worktreeMaker,
  type StartPicks,
  type StartPlan,
} from './start';
import * as fx from './testing/fixtures';
import type { AutoPick, Meter, RoutingGroup, Session, StartAccount, StartOptions } from './types';

const ghostty = { place: 'terminal' as const, label: 'Ghostty' };
const claudeApp = { place: 'claude-app' as const, label: 'Claude app' };
const codexApp = { place: 'codex-app' as const, label: 'Codex app' };

const ACCOUNTS: StartAccount[] = [
  fx.startAccount({ name: 'claude', places: [ghostty, claudeApp] }),
  fx.startAccount({ name: 'claude2', places: [ghostty] }),
  fx.startAccount({ name: 'codex', harness: 'codex', places: [codexApp] }),
];

const NOW = Date.UTC(2026, 8, 24, 12);
const DAY = 86_400_000;

function meter(key: string, percent: number, resetsAt: number | null = null): Meter {
  return fx.meter({ key, percent, resetsAt, severity: percent >= 90 ? 'critical' : 'normal' });
}

/** Auto's own picks of `accounts` as the engine sends them with no numbers to go by (start/groups.rs
 *  `note_picks`, whose tests and auto.rs's are where who goes first is held): those that can start, the
 *  first's harness before the rest. */
function picksOf(accounts: StartAccount[]): AutoPick[] {
  const can = accounts.filter((a) => a.places.length > 0);
  const rest = (a: StartAccount) => a.harness !== can[0].harness;
  return [...can.filter((a) => !rest(a)), ...can.filter(rest)].map((a) => ({ account: a.name, reason: 'first', resetsAt: null, ...(rest(a) && { fallback: true }) }));
}
const pick = (accounts = ACCOUNTS) => autoPick(accounts, picksOf(accounts));

describe('Auto', () => {
  it('starts the first the engine picks of the accounts the box can use', () => {
    const picks: AutoPick[] = [{ account: 'codex', reason: 'pace', resetsAt: NOW + DAY }, { account: 'claude2', reason: 'room', resetsAt: null, model: 'sonnet' }, { account: 'claude', reason: 'first', resetsAt: null }];
    expect(autoPick(ACCOUNTS, picks)).toBe(picks[0]);
    // One that lacks the skill typed, isn't listed any more or can't start here gives way to the next.
    expect(autoPick(ACCOUNTS.filter((a) => a.name !== 'codex'), picks)).toBe(picks[1]);
    expect(autoPick(ACCOUNTS.map((a) => (a.name === 'claude' ? a : { ...a, places: [] })), picks)).toBe(picks[2]);
    expect(autoPick(ACCOUNTS, [])).toBeNull();
    const group: RoutingGroup = { name: 'overflow', strategy: 'fallback', members: [], picks: picks.slice(1) };
    expect(pickFromGroup(group, ACCOUNTS)).toBe(picks[1]);
    // One just made in Settings, or whose boundary lets none of its accounts start, has none.
    expect(pickFromGroup({ ...group, picks: undefined }, ACCOUNTS)).toBeNull();
  });


  it('counts only the group’s limit where a limit is for a group of models', () => {
    // Antigravity's, as start.rs's auto_counts_only_the_models_limits has them.
    const ag = fx.usage({ account: 'agy', harness: 'antigravity', meters: [{ ...meter('model:Gemini', 95), model: 'Gemini' }, { ...meter('model:Claude & GPT', 10), model: 'Claude & GPT' }] });
    const spent = (model: string | null) => metersFor(ag, model).map((m) => m.key);
    expect(spent('gemini-3.8-flash-low')).toEqual(['model:Gemini']);
    expect(spent('claude-sonnet-4-6')).toEqual(['model:Claude & GPT']);
    expect(spent('gpt-oss-120b')).toEqual(['model:Claude & GPT']);
    expect(spent(null)).toEqual(['model:Gemini', 'model:Claude & GPT']);
  });

  it('is only offered with more than one account that can start sessions', () => {
    const can = (a: StartAccount) => a;
    const cant = (a: StartAccount) => ({ ...a, places: [], unavailable: 'no' });
    const lone = [can(ACCOUNTS[0]), cant(ACCOUNTS[1]), cant(ACCOUNTS[2])];
    expect(choices(lone, pick(lone))).toEqual(['claude', 'claude2', 'codex']);
    expect(choices(ACCOUNTS, pick())).toEqual([AUTO, 'claude', 'claude2', 'codex']);
  });

  it('opens where the account it picks can, and resolves to it when you start', () => {
    const p: AutoPick = { account: 'claude2', reason: 'room', resetsAt: null };
    expect(placesFor(AUTO, ACCOUNTS, p)).toEqual([ghostty]);
    expect(placesFor(AUTO, ACCOUNTS, { ...p, account: 'codex' })).toEqual([codexApp]);
    expect(placesFor('claude', ACCOUNTS, p)).toEqual([ghostty, claudeApp]);
    expect(placesFor(null, ACCOUNTS, p)).toEqual([]);
    expect(accountFor(AUTO, p)).toBe('claude2');
    expect(accountFor('codex', p)).toBe('codex');
    expect(accountFor(AUTO, null)).toBeNull();
  });

  // config.rs `auto_group`: a project's group, else `[routing] auto`'s, else Auto's own rule.
  it('starts from the group the start’s project names, else Routing’s', () => {
    const options = { accounts: ACCOUNTS, codexProjects: [], claudeModels: [], autoGroup: 'personal', projectDefaults: { Northwind: 'work' } };
    expect(autoGroupIn(options, 'Northwind')).toBe('work');
    expect(autoGroupIn(options, 'Atlas')).toBe('personal');
    expect(autoGroupIn(options, null)).toBe('personal');
    expect(autoGroupIn({ ...options, autoGroup: undefined }, 'Atlas')).toBe('');
    expect(autoGroupIn({ ...options, projectDefaults: undefined }, 'Northwind')).toBe('personal');
    expect(autoGroupIn(null, 'Northwind')).toBe('');
    const first = (account: string): AutoPick => ({ account, reason: 'first', resetsAt: null });
    const groups: RoutingGroup[] = [
      { name: 'personal', strategy: 'usage', members: [{ account: 'claude', model: '' }], picks: [first('claude')] },
      { name: 'work', strategy: 'usage', members: [{ account: 'claude2', model: '' }], picks: [first('claude2')] },
    ];
    const known = { ...options, groups, autoPicks: [first('codex')] };
    const starts = (o: StartOptions, project: string | null) => autoPicksIn(o, project).map((p) => p.account);
    expect([starts(known, 'Northwind'), starts(known, 'Atlas'), starts({ ...known, autoGroup: undefined }, 'Atlas')]).toEqual([['claude2'], ['claude'], ['codex']]);
    // A group whose accounts can't start leaves nobody, rather than Auto's own pick from outside it.
    expect(starts({ ...known, groups: [{ ...groups[1], picks: [] }] }, 'Northwind')).toEqual([]);
  });

  // The review of #1450: with nobody to pick, the box fell to the first account on the list, which a
  // boundary's group is there to keep the work off.
  it('stays on Auto, starting nothing, where the group it goes by has nobody who can start now', () => {
    const group = (name: string, picks: AutoPick[]): RoutingGroup => ({ name, strategy: 'usage', members: [{ account: 'claude2' }], picks });
    const options: StartOptions = { accounts: ACCOUNTS, codexProjects: [], claudeModels: [], groups: [group('sealed', []), group('open', [{ account: 'claude', reason: 'first', resetsAt: null }])], projectDefaults: { Kestrel: 'sealed', Atlas: 'open' }, autoPicks: picksOf(ACCOUNTS) };
    expect(['Kestrel', 'Atlas', null].map((p) => stoppedGroup(options, p))).toEqual(['sealed', null, null]);
    // The engine leaves an empty list out of what it sends.
    expect(stoppedGroup({ ...options, groups: [{ ...options.groups![0], picks: undefined }] }, 'Kestrel')).toBe('sealed');
    const groups = options.groups!;
    const chosenIn = (project: string, agent: string | null = null) => {
      const [stopped, auto] = [stoppedGroup(options, project), autoPick(ACCOUNTS, autoPicksIn(options, project))];
      const c = startChoice(ACCOUNTS, [], [], auto, agentOptions(ACCOUNTS, [], auto, groups, !!stopped), initialChoice(ACCOUNTS, auto, undefined, groups, !!stopped), { agent, effort: null, place: null, newWorktree: false }, () => undefined, groups);
      return [c.choice, c.account, c.placeNow, nobodyWhy(c, stopped)];
    };
    const why = 'No account in sealed can start a session now. Pick an account to start on that one.';
    expect(chosenIn('Kestrel')).toEqual([AUTO, null, null, why]);
    // So does a group picked by name, wherever that is.
    expect(chosenIn('Atlas', 'sealed')).toEqual(['sealed', null, null, why]);
    // An account picked by name is yours to pick, and anywhere else Auto starts as it did.
    expect(chosenIn('Kestrel', 'claude|')).toEqual(['claude', 'claude', 'terminal', null]);
    expect(chosenIn('Atlas')).toEqual([AUTO, 'claude', 'terminal', null]);
    // Even with a lone account, which isn't the group's.
    expect(initialChoice([ACCOUNTS[0]], null, undefined, groups, true)).toBe(AUTO);
  });

  it('goes by the group of the project a suggested start is in, where the box would start by another', () => {
    const first = (account: string): AutoPick => ({ account, reason: 'first', resetsAt: null });
    const group = (name: string, picks: AutoPick[]): RoutingGroup => ({ name, strategy: 'usage', members: [], picks });
    const options: StartOptions = { accounts: ACCOUNTS, codexProjects: [], claudeModels: [], groups: [group('work', [first('claude2')]), group('sealed', [])], projectDefaults: { Northwind: 'work', Kestrel: 'sealed' }, autoPicks: [first('claude')] };
    const there = (to: string, box: Partial<Parameters<typeof autoPicksThere>[1]> = {}) => autoPicksThere(options, { project: 'Atlas', auto: true, picked: false, ...box }, to)?.map((p) => p.account) ?? null;
    expect([there('Northwind'), there('Atlas'), there('Kestrel')]).toEqual([['claude2'], null, []]);
    // An account picked by hand goes anywhere. One the box came to by itself, the only one that starts
    // here, isn't a stand-in for a group that has nobody.
    expect([there('Northwind', { auto: false, picked: true }), there('Kestrel', { auto: false, picked: true })]).toEqual([null, null]);
    expect([there('Northwind', { auto: false }), there('Kestrel', { auto: false })]).toEqual([null, []]);
  });

  it('carries projects along as their group is renamed or removed', () => {
    const projects = [
      { name: 'Northwind', repos: [], folders: [], default: 'work' },
      { name: 'Atlas', repos: [], folders: [], default: 'personal' },
      { name: 'Kestrel', repos: [], folders: [] },
    ];
    expect(withGroupRenamed(projects, 'work', 'office').map((p) => p.default)).toEqual(['office', 'personal', undefined]);
    expect(withGroupRenamed([{ ...projects[0], default: ' work ' }], 'work', 'office')[0].default, 'written with spaces, as config check takes it').toBe('office');
    const removed = withGroupRenamed(projects, 'work', null);
    expect(removed[0]).toEqual({ name: 'Northwind', repos: [], folders: [] });
    expect(removed.slice(1)).toEqual(projects.slice(1));
  });
});

describe('the sheet opens with', () => {
  const p: AutoPick = { account: 'claude2', reason: 'room', resetsAt: null };

  it('the last choice while it is still offered, else the first one', () => {
    expect(initialChoice(ACCOUNTS, p, 'codex')).toBe('codex');
    expect(initialChoice(ACCOUNTS, p, 'claude3')).toBe(AUTO);
    expect(initialChoice(ACCOUNTS, null, undefined)).toBe('claude');
    const none: StartAccount[] = [fx.startAccount({ name: 'codex2', harness: 'codex', unavailable: 'no' })];
    expect(initialChoice(none, null, undefined)).toBeNull();
  });

  it("the place an account's settings name, over the last one", () => {
    const set = ACCOUNTS.map((a) => (a.name === 'claude' ? { ...a, chosen: 'terminal' as const } : a));
    expect(settledPlace('claude', set, p)).toBe('terminal');
    // Auto goes where the account it picks names.
    expect(settledPlace(AUTO, set, p)).toBeNull();
    expect(settledPlace(AUTO, set, { ...p, account: 'claude' })).toBe('terminal');
  });

  it('Make default keeps a place as the start of the accounts it picks among that can go there', () => {
    expect(keepPlaceFor('claude', ACCOUNTS, 'claude-app')).toEqual(['claude']);
    expect(keepPlaceFor('claude2', ACCOUNTS, 'claude-app')).toEqual([]);
    // Auto's for every account it picks among, so whichever it picks next opens there too.
    const auto = (accounts: StartAccount[], place: 'terminal' | 'claude-app' | 'codex-app') => keepPlaceFor(AUTO, accounts, place, [], picksOf(accounts));
    expect(auto(ACCOUNTS, 'terminal')).toEqual(['claude', 'claude2']);
    expect(auto(ACCOUNTS, 'claude-app')).toEqual(['claude']);
    // Not one that's only left once those are out of room.
    expect(auto(ACCOUNTS, 'codex-app')).toEqual([]);
    expect(auto([...ACCOUNTS].reverse(), 'codex-app')).toEqual(['codex']);
    const group: RoutingGroup = { name: 'pair', strategy: 'fallback', members: [], picks: [{ account: 'codex', reason: 'first', resetsAt: null }, { account: 'claude', reason: 'first', resetsAt: null }] };
    expect(keepPlaceFor('pair', ACCOUNTS, 'terminal', [group])).toEqual(['claude']);
    expect(keepPlaceFor(null, ACCOUNTS, 'terminal')).toEqual([]);
    // And in the panel's copy, so the next open goes there before it reads them again.
    const kept = withChosen({ accounts: ACCOUNTS, codexProjects: [], claudeModels: [] }, ['claude', 'claude2'], 'terminal');
    expect(kept.accounts.map((a) => a.chosen)).toEqual(['terminal', 'terminal', null]);
    expect(settledPlace(AUTO, kept.accounts, p)).toBe('terminal');
  });

  it('offers Make default while one of those accounts starts elsewhere, and ← → step the places', () => {
    // Auto's accounts: claude says the Claude app, claude2 says none, so its first place, Ghostty.
    const mixed = ACCOUNTS.map((a) => (a.name === 'claude' ? { ...a, chosen: 'claude-app' as const } : a));
    expect(keptAt(['claude', 'claude2'], mixed, 'terminal')).toBe(false);
    expect(keptAt(['claude2'], mixed, 'terminal')).toBe(true);
    expect(keptAt(['claude', 'claude2'], ACCOUNTS, 'terminal')).toBe(true);
    expect(keptAt([], ACCOUNTS, 'terminal')).toBe(false);
    const places = ACCOUNTS[0].places;
    expect([placeStep(places, 'terminal', 1), placeStep(places, 'claude-app', 1), placeStep(places, 'terminal', -1), placeStep(places, null, 1)]).toEqual(['claude-app', 'claude-app', 'terminal', 'claude-app']);
  });
});

const MODELS = [
  { id: 'fable', label: 'Fable' },
  { id: 'fable[1m]', label: 'Fable (1M context)' },
  { id: 'opus', label: 'Opus' },
  { id: 'opusplan', label: 'Opus Plan Mode: Opus to plan, Sonnet to build' },
];

describe('the agent menu', () => {
  it('lists Auto, then each account on its default and, for Claude Code in the terminal, on each model', () => {
    expect(agentOptions(ACCOUNTS, MODELS, pick()).map((o) => o.id)).toEqual([
      AUTO,
      'claude|',
      'claude|fable',
      'claude|fable[1m]',
      'claude|opus',
      'claude|opusplan',
      'claude2|',
      'claude2|fable',
      'claude2|fable[1m]',
      'claude2|opus',
      'claude2|opusplan',
      'codex|',
    ]);
    expect(takesModel(ACCOUNTS[2])).toBe(false);
    expect(takesModel({ ...ACCOUNTS[0], places: [claudeApp] })).toBe(false);
  });

  it('lists each account’s own models, and Claude Code’s for a Mac that sends only those', () => {
    const claudeModels = [{ id: 'opus', label: 'Opus' }];
    const claudeEfforts = [{ id: 'high', label: 'High' }];
    const agy: StartAccount = fx.startAccount({ name: 'antigravity', harness: 'antigravity', places: [ghostty], models: [{ id: 'gemini-3.8-flash-low', label: 'Gemini 3.8 Flash (Low)' }], efforts: [], worktree: false });
    // A Mac whose Codealong sends each account's lists: they're taken as sent.
    const sent = withLists({ accounts: [{ ...ACCOUNTS[0], models: claudeModels, efforts: claudeEfforts, worktree: true }, agy], codexProjects: [], claudeModels: [], claudeEfforts: [] });
    expect(sent.map((a) => [a.name, a.models?.map((m) => m.id), a.efforts?.length, a.worktree])).toEqual([['claude', ['opus'], 1, true], ['antigravity', ['gemini-3.8-flash-low'], 0, false]]);
    // An older one sends only Claude Code's, which go to its Claude Code accounts.
    const older = withLists({ accounts: [ACCOUNTS[0], ACCOUNTS[2]], codexProjects: [], claudeModels, claudeEfforts });
    expect(older.map((a) => [a.name, a.models?.length, a.efforts?.length, a.worktree])).toEqual([['claude', 1, 1, true], ['codex', 0, 0, false]]);
    // Any account that lists models takes one on the command line, and the menu offers its own.
    expect(takesModel(agy)).toBe(true);
    expect(takesModel({ ...agy, models: [] })).toBe(false);
    expect(agentOptions(sent, [], null).filter((o) => o.model).map((o) => `${o.choice}|${o.model}`)).toEqual(['claude|opus', 'antigravity|gemini-3.8-flash-low']);
  });

  it('reads an id back as the choice and model it stands for', () => {
    for (const [choice, model] of [
      [AUTO, null],
      ['claude2', null],
      ['claude2', 'fable[1m]'],
      ['my.acct-2', 'claude-opus-5-5'],
    ] as const) {
      expect(parseAgent(agentId(choice, model))).toEqual({ choice, model });
    }
  });

  it('names models the way you’d say them', () => {
    expect(modelName('fable[1m]', MODELS)).toBe('Fable 1M');
    expect(modelName('opusplan', MODELS)).toBe('Opus Plan Mode');
    expect(modelName('claude-fable-5-1', MODELS)).toBe('Fable 5.1');
    expect(modelName('claude-fable-5-1[1m]', MODELS)).toBe('Fable 5.1 1M');
    expect(modelName('claude-haiku-4-5-20251001', MODELS)).toBe('Haiku 4.5');
    expect(modelName('claude-sonnet-5', MODELS)).toBe('Sonnet 5');
    expect(modelName('sonnet[1m]', MODELS)).toBe('sonnet 1M');
    expect(modelName('gpt-5.5', MODELS)).toBe('gpt-5.5');
  });

  it('knows the family of models a limit of its own is for', () => {
    expect(modelFamily('claude-fable-5-1[1m]')).toBe('fable');
    expect(modelFamily('opusplan')).toBe('opus');
    expect(modelFamily(null)).toBeNull();
  });
});

// The quick panel's words for a start, pinned as they read: a change to one shows here.
describe('what the quick panel says of a start', () => {
  const models = [
    { id: 'opus', label: 'Opus: the most capable' },
    { id: 'haiku', label: 'Haiku: the fastest' },
  ];
  const where = { repo: 'app', callsign: 'feature' };
  const plan = (over: Partial<StartPlan>): StartPlan => ({ lane: where, account: 'work', place: 'terminal', mac: null, reading: false, newWorktree: false, onModel: '', prompted: false, terminal: 'Ghostty', behind: false, ...over });

  it('says what each place does with the session', () => {
    expect(startHappens(plan({}))).toBe('Starts work in feature in Ghostty.');
    expect(startHappens(plan({ prompted: true, onModel: ' on Opus' }))).toBe('Starts work on Opus in feature in Ghostty.');
    expect(startHappens(plan({ newWorktree: true }))).toBe('Claude Code makes a new worktree of app and starts work there in Ghostty.');
    expect(startHappens(plan({ place: 'background', prompted: true }))).toBe('Starts work in feature in the background. Attach a terminal any time.');
    // Nothing typed: nothing starts until the new session that opens for it sends its prompt.
    expect(startHappens(plan({ place: 'background' }))).toBe('Starts work in feature in the background, on the first prompt you send from the new session that opens for it.');
    expect(startHappens(plan({ place: 'background', behind: true }))).toBe('Starts work in feature in Ghostty, behind your windows, on the first prompt you send from the new session that opens for it.');
    expect(startHappens(plan({ place: 'codealong' }))).toBe('Codealong runs work in feature, on the first prompt you send from the new session that opens for it.');
    expect(startHappens(plan({ place: 'background', newWorktree: true, prompted: true }))).toBe('Claude Code makes a new worktree of app and starts work there in the background. Attach a terminal any time.');
    expect(startHappens(plan({ place: 'background', behind: true, prompted: true }))).toBe('Starts work in feature in Ghostty, behind your windows.');
    expect(startHappens(plan({ place: 'codealong', prompted: true }))).toBe('Codealong runs work in feature. Its panel here shows the reply, takes the next prompt and answers what it asks.');
    expect(startHappens(plan({ place: 'claude-app' }))).toBe('The Claude app opens a new session in feature. You send it from there.');
    expect(startHappens(plan({ place: 'claude-app', prompted: true }))).toBe('The Claude app opens a new session in feature with this prompt filled in. You send it from there.');
    expect(startHappens(plan({ place: 'codex-app' }))).toBe('Codex opens a new thread in feature. You write the prompt there.');
    expect(startHappens(plan({ place: 'codex-app', prompted: true }))).toBe('The Codex app starts a new thread in feature on this prompt.');
    expect(startHappens(plan({ place: 'codex-app', prompted: true, onModel: ' on GPT-6-Sol at high effort' }))).toBe('The Codex app starts a new thread on GPT-6-Sol at high effort in feature on this prompt.');
  });

  it('waits for the first prompt only where nothing of its own opens to write it in', () => {
    expect(startsOnFirstSend('background', false)).toBe(true);
    expect(startsOnFirstSend('codealong', false)).toBe(true);
    expect(startsOnFirstSend('background', true)).toBe(false);
    expect(startsOnFirstSend('codealong', true)).toBe(false);
    // A terminal and the apps open a box of their own to write the prompt in.
    for (const p of ['terminal', 'claude-app', 'codex-app', null] as const) expect(startsOnFirstSend(p, false)).toBe(false);
  });

  it('says a chat starts on its own', () => {
    const chat = { repo: 'Chats', callsign: 'Chats', startsChats: true };
    expect(startHappens(plan({ lane: chat, prompted: true }))).toBe('Starts work in a folder of its own in Ghostty.');
    expect(startHappens(plan({ lane: chat, place: 'claude-app' }))).toBe('The Claude app opens a new session in a folder of its own. You send it from there.');
    expect(startTitleWords({ ...chat, origin: 'script' }, false)).toBe('Start a general chat');
    expect(startWhereWords({ ...chat, project: 'Elsewhere' })).toBe('General chat');
    expect(startingLabel('background', 'work', '', chat, false, null)).toBe('Starting work in a chat of its own in the background…');
  });

  it('says why nothing can start, or nothing when it’s only the account or place missing', () => {
    expect(startHappens(plan({ lane: null }))).toBe('No worktrees in this project yet.');
    expect(startHappens(plan({ lane: null, reading: true }))).toBe('Reading worktrees…');
    expect(startHappens(plan({ lane: null, mac: { name: 'Studio', error: null } }))).toBe('No worktrees in this project on Studio.');
    expect(startHappens(plan({ lane: null, mac: { name: null, error: null } }))).toBe('No worktrees in this project on That machine.');
    expect(startHappens(plan({ account: null }))).toBe('');
    expect(startHappens(plan({ place: null, mac: { name: 'Studio', error: null } }))).toBe('');
    expect(startHappens(plan({ place: null, mac: { name: 'Studio', error: 'it timed out' } }))).toBe('Studio didn’t say where its accounts can start: it timed out');
  });

  it('puts another Mac’s name first', () => {
    expect(startHappens(plan({ mac: { name: 'Studio', error: null } }))).toBe('On Studio: Starts work in feature in Ghostty.');
    expect(startHappens(plan({ mac: { name: null, error: null } }))).toBe('On That machine: Starts work in feature in Ghostty.');
  });

  it('titles a start by where it starts, as Jev’s suggestions do', () => {
    expect(startTitleWords({ ...where, origin: 'main' }, false)).toBe('Start in feature (main)');
    expect(startTitleWords({ ...where, origin: 'script' }, false)).toBe('Start in feature');
    expect(startTitleWords({ ...where, origin: 'main' }, true)).toBe('Start in a new worktree of app');
    expect(startWhereWords({ ...where, project: 'Work' })).toBe('Work · app');
  });

  it('labels a start while it’s under way', () => {
    expect(startingLabel('terminal', 'work', ' on Opus', where, false, null)).toBe('Starting work on Opus in feature…');
    expect(startingLabel('background', 'work', '', where, true, 'Studio')).toBe('Starting work in a new worktree of app in the background on Studio…');
    expect(startingLabel('codealong', 'work', '', where, false, null)).toBe('Starting work in Codealong…');
    expect(startingLabel('claude-app', 'work', '', where, false, null)).toBe('Opening a new session in the Claude app…');
    expect(startingLabel('codex-app', 'work', '', where, false, 'Studio')).toBe('Opening a new thread in Codex on Studio…');
  });

  it('says the model and effort it starts on', () => {
    expect(onModelWords(null, null, models)).toBe('');
    expect(onModelWords('opus', null, models)).toBe(' on Opus');
    expect(onModelWords('opus', 'High', models)).toBe(' on Opus at high effort');
    expect(onModelWords(null, 'Extra', models)).toBe(' at extra effort');
    expect(onModelWords('gpt-6.3-astra', 'Persistent', [{ id: 'gpt-6.3-astra', label: 'GPT-6.3 Astra' }])).toBe(' on GPT-6.3 Astra in persistent mode');
    expect(onModelWords(null, 'Persistent', models)).toBe(' in persistent mode');
  });

  it('says on the agent chip which model, or who picks it', () => {
    expect(modelWords(true, 'terminal', 'claude', 'haiku', 'opus', models)).toBe('Haiku');
    expect(modelWords(true, 'terminal', 'claude', null, 'opus', models)).toBe('Opus');
    expect(modelWords(true, 'terminal', 'claude', null, null, models)).toBe('default model');
    expect(modelWords(false, 'claude-app', 'claude', null, 'opus', models)).toBe('model chosen in the Claude app');
    expect(modelWords(false, 'codex-app', 'codex', null, null, models)).toBe('model chosen in Codex');
    expect(modelWords(false, 'terminal', 'opencode', null, null, models)).toBe('OpenCode’s model');
    expect(modelWords(false, 'terminal', 'codex', null, null, models)).toBe('Codex’s model');
    expect(modelWords(false, 'terminal', 'antigravity', null, null, models)).toBe('Antigravity’s model');
    expect(modelWords(false, 'terminal', 'claude', null, null, models)).toBeNull();
  });

  it('puts the account, Auto’s pick, the model and the effort on the agent chip', () => {
    const chip = (over: Partial<Parameters<typeof agentChipWords>[0]>) => agentChipWords({ auto: false, account: 'work', accounts: 2, remote: null, model: 'Opus', effortWord: null, ...over });
    expect(chip({})).toEqual({ label: 'work', detail: 'Opus', effort: '' });
    expect(chip({ auto: true, effortWord: 'High' })).toEqual({ label: 'Auto', detail: 'work · Opus', effort: 'High effort' });
    expect(chip({ model: 'GPT-6.3 Astra', effortWord: 'Persistent' })).toEqual({ label: 'work', detail: 'GPT-6.3 Astra', effort: 'Persistent' });
    expect(effortPhrase('High')).toBe('High effort');
    expect(effortPhrase('Persistent')).toBe('Persistent');
    expect(effortPhrase('persistent')).toBe('Persistent');
    expect(chip({ account: null, model: null })).toEqual({ label: 'No account', detail: '', effort: '' });
    expect(chip({ accounts: 0 }).label).toBe('No accounts');
    expect(chip({ accounts: 0, remote: { read: false, error: null } }).label).toBe('Reading accounts…');
    expect(chip({ accounts: 0, remote: { read: false, error: 'no answer' } }).label).toBe('Couldn’t read its accounts');
    expect(chip({ accounts: 0, remote: { read: true, error: null } }).label).toBe('No accounts');
  });

  it('says why Auto picks what it does', () => {
    const why = (reason: AutoPick['reason'], over: Partial<AutoPick> = {}) => autoWhy({ account: 'work', reason, resetsAt: null, ...over }, NOW);
    const spent = fx.meter({ label: 'Fable', percent: 91.4 });
    expect(why('room', { fallback: true })).toBe('preferred accounts are near their limits');
    expect(why('room', { spent })).toBe('Fable’s week is 91% used');
    expect(why('reset', { resetsAt: NOW + DAY })).toBe(`week resets ${resetsPhrase(NOW + DAY, NOW)}`);
    expect(why('reset')).toBe('');
    expect(why('room')).toBe('most room');
    expect(why('first')).toBe('');
    // Its own words for an account paced against its reset, whichever harness it's of.
    expect(why('pace', { resetsAt: NOW + DAY, fallback: true })).toBe(`paced · resets ${resetsPhrase(NOW + DAY, NOW)}`);
    expect([why('pace'), why('pace', { resetsAt: NOW + DAY, spent })]).toEqual(['paced', 'Fable’s week is 91% used']);
  });

  it('writes the agent menu’s lines', () => {
    const accounts = [fx.startAccount({ name: 'claude', places: [ghostty], defaultModel: 'opus' }), fx.startAccount({ name: 'codex', harness: 'codex', places: [ghostty] })];
    expect(autoOptionWords({ account: 'claude', reason: 'room', resetsAt: null }, accounts, models, NOW)).toEqual({ text: 'auto', also: 'claude Claude Code opus Opus', detail: 'claude · Opus', why: 'most room' });
    expect(autoOptionWords({ account: 'codex', reason: 'first', resetsAt: null, fallback: true }, accounts, models, NOW)).toEqual({ text: 'auto', also: 'codex Codex', detail: 'codex', why: 'preferred accounts are near their limits' });

    expect(accountHeadWords(accounts[0], fx.usage({ account: 'claude', plan: 'Max' }), 'No usage yet')).toEqual({ detail: 'Claude Code · Max', note: 'No usage yet' });
    expect(accountHeadWords(fx.startAccount({ name: 'off', harness: 'codex' }), undefined, 'No usage yet')).toEqual({ detail: 'Codex', note: 'Can’t start from here' });

    const claude = accounts[0];
    expect(agentOptionWords({ model: 'opus' }, claude, models)).toEqual({ text: 'claude Claude Code opus Opus', label: 'Opus', detail: 'the most capable' });
    expect(agentOptionWords({ model: 'opus[1m]' }, claude, models)).toEqual({ text: 'claude Claude Code opus[1m] opus 1M', label: 'opus 1M', detail: null });
    expect(agentOptionWords({ model: null }, claude, models)).toEqual({ text: 'claude Claude Code default Opus', label: 'Opus', detail: 'Default' });
    expect(agentOptionWords({ model: null }, fx.startAccount({ name: 'c2', places: [ghostty] }), models).label).toBe('Default');
    const codexCli = fx.startAccount({ name: 'codex', harness: 'codex', places: [ghostty], models: [{ id: 'gpt', label: 'GPT' }] });
    expect(agentOptionWords({ model: null }, codexCli, models)).toEqual({ text: 'codex Codex default', label: 'Default', detail: 'The one Codex starts on' });
    expect(agentOptionWords({ model: null }, fx.startAccount({ name: 'codex', harness: 'codex', places: [codexApp] }), models)).toEqual({ text: 'codex Codex default', label: 'codex', detail: 'The model is chosen in Codex' });
    expect(agentOptionWords({ model: null }, fx.startAccount({ name: 'oc', harness: 'opencode', places: [ghostty], models: [] }), models).detail).toBe('The model comes from OpenCode’s settings');
    expect(agentOptionWords({ model: null }, fx.startAccount({ name: 'ag', harness: 'antigravity', places: [ghostty], models: [] }), models).detail).toBeNull();
    expect(agentOptionWords({ model: null }, fx.startAccount({ name: 'out', harness: 'codex', unavailable: 'Not signed in' }), models)).toEqual({ text: 'out Codex default', label: 'out', detail: 'Not signed in' });
  });

  it('says beside the effort levels who picks, or that Haiku takes none', () => {
    expect(effortNote('opencode', null)).toBe('OpenCode picks its own');
    // A Codex account lists its levels from a Codealong that knows them.
    expect(effortNote('codex', null)).toBe('Codex picks its own');
    expect(effortNote('codex', 'gpt-6-sol', true)).toBeNull();
    expect(effortNote('claude', 'haiku')).toBe('Haiku takes none');
    expect(effortNote(null, 'claude-haiku-4-5')).toBe('Haiku takes none');
    expect(effortNote('claude', 'opus')).toBeNull();
  });

  it('names what Default effort resolves to and where it comes from', () => {
    const levels = [
      { id: 'low', label: 'Low' },
      { id: 'high', label: 'High' },
      { id: 'xhigh', label: 'Extra' },
    ];
    expect(effortLabel(levels, 'xhigh')).toBe('Extra');
    expect(effortLabel(levels, 'ultra')).toBe('ultra');
    expect(effortLabel(levels, null)).toBeNull();
    expect(effortDefaultLabel(levels, 'xhigh')).toBe('Default (Extra)');
    expect(effortDefaultLabel(levels, null)).toBe('Default');
    expect(effortDefaultTitle('claude', 'xhigh', 'account', 'claude-work', levels)).toBe('claude-work’s default effort in Codealong (Extra)');
    expect(effortDefaultTitle('claude', 'high', 'harness', 'claude-work', levels)).toBe('Claude Code’s default effort in Codealong (High)');
    expect(effortDefaultTitle('claude', 'xhigh', 'native', 'claude-work', levels)).toBe('The account’s own: settings.json’s effortLevel (Extra)');
    expect(effortDefaultTitle('codex', 'high', 'native', 'codex', levels)).toBe('The account’s own: config.toml’s model_reasoning_effort (High)');
    expect(effortDefaultTitle('codex', null, null, 'codex', levels)).toBe('The account’s own: config.toml’s model_reasoning_effort, else the model’s');
  });

  it('says what the New worktree box does there', () => {
    expect(newWorktreeTitle(true, 'terminal', 'claude')).toBe('Claude Code makes the worktree: its folder, branch and base.');
    expect(newWorktreeTitle(true, 'terminal', 'antigravity', true)).toBe('Codealong makes the worktree in .codealong/worktrees, from the default branch.');
    expect(newWorktreeTitle(true, 'codealong', 'claude', true)).toBe('Codealong makes the worktree in .codealong/worktrees, from the default branch.');
    expect(newWorktreeTitle(true, null, null)).toBe('It makes the worktree: its folder, branch and base.');
    expect(newWorktreeTitle(false, 'background', 'codex')).toBe('Codex can’t start in a new worktree from here.');
    expect(newWorktreeTitle(false, 'claude-app', 'claude')).toBe('The app has its own worktree choice; pick it there before you send.');
    expect(newWorktreeTitle(false, null, null)).toBe('The app has its own worktree choice; pick it there before you send.');
  });

  it('knows which places start the command line, and which take a model', () => {
    expect((['terminal', 'background', 'codealong', 'claude-app', 'codex-app'] as const).map((p) => [onCommandLine(p), placeTakesModel(p), placeTakesModel(p, true)])).toEqual([
      [true, true, true],
      [true, true, true],
      [false, true, true],
      [false, false, false],
      // Codealong makes the thread a start in the Codex app runs; a resume goes as its box sends.
      [false, true, false],
    ]);
  });

  it('says each place under its name in the menu of places, and that the apps go on their own model', () => {
    expect(placeNote('terminal')).toBe('A new tab, in front');
    expect(placeNote('background')).toBe('No window; attach a terminal any time');
    expect(placeNote('background', true)).toBe('A tab behind your windows');
    expect(placeNote('codealong')).toBe('Its panel here takes your replies');
    expect(placeNote('claude-app')).toBe('On the app’s own model');
    expect(placeNote('codex-app')).toBe('A new thread there, on the model picked');
    expect(placeNote('codex-app', false, true)).toBe('On the app’s own model');
  });
});

describe('startChoice', () => {
  const models = [
    { id: 'opus', label: 'Opus: the most capable' },
    { id: 'haiku', label: 'Haiku: the fastest' },
  ];
  const efforts = [
    { id: 'high', label: 'High' },
    { id: 'max', label: 'Max' },
  ];
  const background = { place: 'background' as const, label: 'Background' };
  const codealong = { place: 'codealong' as const, label: 'Codealong' };
  const accounts = [
    fx.startAccount({ name: 'claude', places: [ghostty, background, claudeApp], defaultModel: 'opus', models, efforts, worktree: true, codealongWorktree: true }),
    fx.startAccount({ name: 'claude2', places: [ghostty, codealong], defaultModel: 'haiku', models, efforts, worktree: true, codealongWorktree: true }),
    fx.startAccount({ name: 'codex', harness: 'codex', places: [codexApp], codealongWorktree: true }),
  ];
  const none: StartPicks = { agent: null, effort: null, place: null, newWorktree: false };
  const choose = (picks: Partial<StartPicks>, auto: AutoPick[] = picksOf(accounts), lastPlace: (c: string) => 'terminal' | 'background' | undefined = () => undefined) => {
    const pick = autoPick(accounts, auto);
    return startChoice(accounts, models, efforts, pick, agentOptions(accounts, models, pick), initialChoice(accounts, pick, undefined), { ...none, ...picks }, lastPlace);
  };

  it('starts with the first choice, Auto, on its account’s first place and own model', () => {
    const c = choose({});
    expect([c.agentNow, c.autoFor, c.account, c.placeNow, c.takesAModel, c.modelNow, c.startsOn, c.modelShown]).toEqual([AUTO, true, 'claude', 'terminal', true, null, 'opus', 'Opus']);
    expect(c.places.map((p) => p.place)).toEqual(['terminal', 'background', 'claude-app']);
  });

  it('goes back to the first choice when the one picked isn’t offered', () => {
    expect(choose({ agent: 'gone|' }).agentNow).toBe(AUTO);
  });

  it('keeps to the places that take a model once a model or an effort is picked', () => {
    const c = choose({ agent: agentId('claude', 'haiku') });
    expect([c.choice, c.chosenModel, c.autoFor, c.modelNow, c.startsOn, c.modelShown]).toEqual(['claude', 'haiku', false, 'haiku', 'haiku', 'Haiku']);
    expect(c.places.map((p) => p.place)).toEqual(['terminal', 'background']);
    expect(choose({ agent: agentId('claude', null), effort: 'high' }).places.map((p) => p.place)).toEqual(['terminal', 'background']);
    expect(choose({ agent: agentId('codex', null), effort: 'high' }).places.map((p) => p.place)).toEqual(['codex-app']);
  });

  it('opens where it was picked to while that’s offered, else where it last opened, else first', () => {
    expect(choose({ agent: agentId('claude', null), place: 'claude-app' }).placeNow).toBe('claude-app');
    expect(choose({ agent: agentId('claude', null) }, undefined, (c) => (c === 'claude' ? 'background' : undefined)).placeNow).toBe('background');
    expect(choose({ agent: agentId('claude2', null), place: 'claude-app' }).placeNow).toBe('terminal');
  });

  it('asks only where nothing settles it where it last opened', () => {
    const settled = accounts.map((a) => (a.name === 'claude' ? { ...a, chosen: 'claude-app' as const } : a));
    const asked: string[] = [];
    const pick = autoPick(settled, picksOf(settled));
    const c = startChoice(settled, models, efforts, pick, agentOptions(settled, models, pick), 'claude', { ...none, agent: agentId('claude', null) }, (ch) => {
      asked.push(ch);
      return 'background';
    });
    expect([c.placeNow, asked]).toEqual(['claude-app', []]);
  });

  it('gives the effort only where the model goes, and not to Haiku', () => {
    expect([choose({ effort: 'max' }).effortNow, choose({ effort: 'max' }).effortWord]).toEqual(['max', 'Max']);
    expect(choose({ agent: agentId('claude', null), place: 'claude-app', effort: 'max' }).placeNow).toBe('terminal');
    expect(choose({ agent: agentId('claude2', null), effort: 'max' })).toMatchObject({ startsOn: 'haiku', effortModel: 'haiku', effortNow: null, effortWord: null });
    expect(choose({ agent: agentId('codex', null), effort: 'max' })).toMatchObject({ takesAModel: false, effortNow: null, modelShown: 'model chosen in Codex', harness: 'codex' });
  });

  it('narrows offered efforts to what the chosen model supports', () => {
    const codexEfforts = [
      { id: 'low', label: 'Low' },
      { id: 'medium', label: 'Medium' },
      { id: 'high', label: 'High' },
      { id: 'xhigh', label: 'Extra high' },
      { id: 'max', label: 'Max' },
      { id: 'ultra', label: 'Ultra' },
      { id: 'persistent', label: 'Persistent' },
    ];
    const codexModels = [
      { id: 'gpt-6.3-astra', label: 'GPT-6.3 Astra', efforts: ['low', 'medium', 'high', 'xhigh', 'max', 'ultra', 'persistent'] },
      { id: 'gpt-6-luna', label: 'GPT-6 Luna', efforts: ['low', 'medium', 'high', 'xhigh', 'max'] },
      { id: 'gpt-6-sol', label: 'GPT-6 Sol' },
    ];
    expect(effortsForModel(codexEfforts, codexModels, 'gpt-6-luna').map((e) => e.id)).toEqual(['low', 'medium', 'high', 'xhigh', 'max']);
    expect(effortsForModel(codexEfforts, codexModels, 'gpt-6-luna', 'persistent').map((e) => e.id)).toEqual(['low', 'medium', 'high', 'xhigh', 'max', 'persistent']);
    expect(effortsForModel(codexEfforts, codexModels, 'gpt-6.3-astra').map((e) => e.id)).toEqual(['low', 'medium', 'high', 'xhigh', 'max', 'ultra', 'persistent']);
    expect(effortsForModel(codexEfforts, codexModels, 'gpt-6-sol').map((e) => e.id)).toEqual(codexEfforts.map((e) => e.id));

    const codexAcct = fx.startAccount({ name: 'codex', harness: 'codex', places: [ghostty, codealong], defaultModel: 'gpt-6.3-astra', models: codexModels, efforts: codexEfforts });
    const pick = autoPick([codexAcct], picksOf([codexAcct]));
    const astra = startChoice([codexAcct], codexModels, codexEfforts, pick, agentOptions([codexAcct], codexModels, pick), 'codex', { ...none, agent: agentId('codex', 'gpt-6.3-astra'), effort: 'persistent' }, () => undefined);
    expect([astra.efforts.map((e) => e.id), astra.effortNow, astra.effortWord, astra.effortShown]).toEqual([['low', 'medium', 'high', 'xhigh', 'max', 'ultra', 'persistent'], 'persistent', 'Persistent', 'persistent']);
    const luna = startChoice([codexAcct], codexModels, codexEfforts, pick, agentOptions([codexAcct], codexModels, pick), 'codex', { ...none, agent: agentId('codex', 'gpt-6-luna'), effort: 'persistent' }, () => undefined);
    expect([luna.efforts.map((e) => e.id), luna.effortNow, luna.effortWord, luna.effortShown]).toEqual([['low', 'medium', 'high', 'xhigh', 'max'], null, null, null]);

    const lunaEfforts = effortsForModel(codexEfforts, codexModels, 'gpt-6-luna');
    const miniEfforts = [
      { id: 'medium', label: 'Medium' },
      { id: 'high', label: 'High' },
    ];
    expect(nearestEffort(codexEfforts, lunaEfforts, 'persistent')).toBe('max');
    expect(nearestEffort(codexEfforts, lunaEfforts, 'ultra')).toBe('max');
    expect(nearestEffort(codexEfforts, lunaEfforts, 'high')).toBe('high');
    expect(nearestEffort(codexEfforts, miniEfforts, 'low')).toBe('medium');
    expect(nearestEffort(codexEfforts, lunaEfforts, 'unknown')).toBeNull();
    expect(defaultEffortForModel(codexEfforts, lunaEfforts, 'persistent', 'account')).toBe('max');
    expect(defaultEffortForModel(codexEfforts, lunaEfforts, 'persistent', 'harness')).toBe('max');
    expect(defaultEffortForModel(codexEfforts, lunaEfforts, 'persistent', 'native')).toBeNull();
    expect(defaultEffortForModel(codexEfforts, codexEfforts, 'persistent', 'account')).toBe('persistent');
    expect(defaultEffortForModel(codexEfforts, lunaEfforts, null, 'account')).toBeNull();
  });

  it('makes a new worktree on the command line or in Codealong, not in desktop apps', () => {
    expect(choose({ newWorktree: true })).toMatchObject({ makesWorktree: true, codealongMakesWorktree: false, inNewWorktree: true });
    expect(choose({ agent: agentId('claude2', null), place: 'codealong', newWorktree: true })).toMatchObject({ placeNow: 'codealong', makesWorktree: true, codealongMakesWorktree: true, inNewWorktree: true });
    expect(choose({ agent: agentId('claude', null), place: 'claude-app', newWorktree: true })).toMatchObject({ placeNow: 'claude-app', makesWorktree: false, inNewWorktree: false });
    expect(choose({ agent: agentId('codex', null), newWorktree: true })).toMatchObject({ makesWorktree: false, inNewWorktree: false });
    // Non-native harnesses (Antigravity, Codex in terminal) get Codealong-made worktrees when the
    // Mac advertises `codealongWorktree`, and stay disabled on older Macs without it.
    const withAg = [...accounts, fx.startAccount({ name: 'ag', harness: 'antigravity', places: [ghostty, background], codealongWorktree: true })];
    const pickAg = autoPick(withAg, picksOf(withAg));
    expect(startChoice(withAg, models, efforts, pickAg, agentOptions(withAg, models, pickAg), initialChoice(withAg, pickAg, undefined), { ...none, agent: agentId('ag', null), newWorktree: true }, () => undefined)).toMatchObject({
      placeNow: 'terminal',
      makesWorktree: true,
      codealongMakesWorktree: true,
      inNewWorktree: true,
    });
    const older = withAg.map((a) => ({ ...a, codealongWorktree: false }));
    const pickOlder = autoPick(older, picksOf(older));
    expect(startChoice(older, models, efforts, pickOlder, agentOptions(older, models, pickOlder), initialChoice(older, pickOlder, undefined), { ...none, agent: agentId('ag', null), newWorktree: true }, () => undefined)).toMatchObject({
      makesWorktree: false,
      inNewWorktree: false,
    });
    expect(startChoice(older, models, efforts, pickOlder, agentOptions(older, models, pickOlder), initialChoice(older, pickOlder, undefined), { ...none, agent: agentId('claude2', null), place: 'codealong', newWorktree: true }, () => undefined)).toMatchObject({
      makesWorktree: false,
      inNewWorktree: false,
    });
  });

  it('starts Auto on the next model when its own is nearly used, and speaks of that one', () => {
    const spent = fx.meter({ key: 'model:opus', model: 'Opus', percent: 95 });
    const c = choose({}, [{ account: 'claude', reason: 'room', resetsAt: null, model: 'sonnet', spent }]);
    expect([c.account, c.modelNow, c.startsOn, c.effortModel]).toEqual(['claude', 'sonnet', 'sonnet', 'sonnet']);
    // It isn't a model anyone asked for, so its app, which takes none, is still a place to start.
    expect(c.places.map((p) => p.place)).toEqual(['terminal', 'background', 'claude-app']);
    expect(choose({ place: 'claude-app' }, [{ account: 'claude', reason: 'room', resetsAt: null, model: 'sonnet', spent }]).modelNow).toBeNull();
  });
});

describe('a new worktree’s maker', () => {
  it('is who makes one where', () => {
    const both = fx.startAccount({ name: 'claude', worktree: true, codealongWorktree: true });
    expect([worktreeMaker(both, 'terminal'), worktreeMaker(both, 'background'), worktreeMaker(both, 'codealong'), worktreeMaker(both, 'claude-app'), worktreeMaker(both, null), worktreeMaker(undefined, 'terminal')]).toEqual(['harness', 'harness', 'codealong', null, null, null]);
    const codealongOnly = fx.startAccount({ name: 'codex', worktree: false, codealongWorktree: true });
    expect([worktreeMaker(codealongOnly, 'terminal'), worktreeMaker(codealongOnly, 'codex-app')]).toEqual(['codealong', null]);
  });
});

describe('resuming a session that isn’t running', () => {
  const models = [
    { id: 'opus', label: 'Opus' },
    { id: 'haiku', label: 'Haiku' },
  ];
  const efforts = [{ id: 'high', label: 'High' }];
  const background = { place: 'background' as const, label: 'Background' };
  const codealong = { place: 'codealong' as const, label: 'Codealong' };
  // Its `start` setting says new sessions start in the Claude app; that's not where one goes on.
  const claude = fx.startAccount({ name: 'claude', places: [claudeApp, ghostty, background, codealong], resumes: ['claude-app', 'terminal', 'background', 'codealong'], chosen: 'claude-app', defaultModel: 'opus', models, efforts });
  const none = { agent: null, effort: null, place: null };

  it('offers only where its sessions go on, without the account’s start setting', () => {
    const a = resumeAccount({ ...claude, resumes: ['terminal', 'codealong'] });
    expect([a.places.map((p) => p.place), a.chosen]).toEqual([['terminal', 'codealong'], null]);
    // A Mac from before resuming had a place offers none.
    expect(resumeAccount({ ...claude, resumes: undefined }).places).toEqual([]);
  });

  it('goes on in Codealong on its own model when offered, else a terminal, unless it went on elsewhere last', () => {
    const c = resumeChoice(claude, [], none, undefined);
    expect([c.placeNow, c.modelNow, c.effortNow, c.modelShown]).toEqual(['codealong', null, null, 'Opus']);
    expect(c.places.map((p) => p.place)).toEqual(['claude-app', 'terminal', 'background', 'codealong']);
    expect(resumeChoice(claude, [], none, 'terminal').placeNow).toBe('terminal');
    expect(resumeIn(resumeChoice(claude, [], { ...none, place: 'background' }, 'codealong'))).toEqual({ place: 'background', model: null, effort: null });
    // Without Codealong offered, it falls back to a terminal rather than the app.
    const noAcp = fx.startAccount({ name: 'claude', places: [claudeApp, ghostty, background], resumes: ['claude-app', 'terminal', 'background'], defaultModel: 'opus', models, efforts });
    expect(resumeChoice(noAcp, [], none, undefined).placeNow).toBe('terminal');
  });

  it('asks for a model and effort as a start does: only where they go, so the app drops out', () => {
    const c = resumeChoice(claude, [], { agent: agentId('claude', 'haiku'), effort: 'high', place: null }, undefined);
    expect(c.places.map((p) => p.place)).toEqual(['terminal', 'background', 'codealong']);
    expect(resumeIn(c)).toEqual({ place: 'codealong', model: 'haiku', effort: null });
    // Haiku takes no effort; Opus does.
    expect(resumeIn(resumeChoice(claude, [], { agent: agentId('claude', 'opus'), effort: 'high', place: 'codealong' }, undefined))).toEqual({ place: 'codealong', model: 'opus', effort: 'high' });
    // The app picks its own.
    expect(resumeIn(resumeChoice(claude, [], { ...none, place: 'claude-app' }, undefined))).toEqual({ place: 'claude-app', model: null, effort: null });
  });

  it('takes a place picked from Rex to Codealong, keeping a model only where the place takes one', () => {
    const haiku = { agent: agentId('claude', 'haiku'), effort: 'high', place: 'terminal' as const };
    expect(withResumePlace(haiku, 'codealong')).toEqual({ ...haiku, place: 'codealong' });
    expect(resumeIn(resumeChoice(claude, [], withResumePlace(none, 'codealong'), 'terminal'))).toEqual({ place: 'codealong', model: null, effort: null });
    // The app picks its own model, so the one picked goes.
    expect(withResumePlace(haiku, 'claude-app')).toEqual({ ...haiku, agent: null, place: 'claude-app' });
  });

  describe('in a mode', () => {
    const mode = (id: string, label: string) => ({ id, label, kind: 'other' as const, detail: '' });
    // Claude Code’s, at its command line and through claude-agent-acp.
    const offered = [mode('default', 'Manual'), mode('plan', 'Plan'), mode('auto', 'Auto'), mode('bypassPermissions', 'Bypass')];
    const atPrompt = { offered, kept: ['plan'], otherwise: 'auto' };
    const inCodealong = { offered, kept: offered.map((m) => m.id) };
    const ran = (label: string) => ({ kind: 'other' as const, label, detail: '' });
    const places = [{ ...ghostty, modes: atPrompt }, { ...codealong, modes: inCodealong }, claudeApp];

    it('says the mode it will go on in, which isn’t always the one it ran in', () => {
      // A terminal starts it in the account’s default unless it was planning (Claude Code 2.1.358).
      expect(goesOnInMode(atPrompt, ran('Bypass'))?.id).toBe('auto');
      expect(goesOnInMode(atPrompt, ran('Plan'))?.id).toBe('plan');
      expect(goesOnInMode(inCodealong, ran('Bypass'))?.id).toBe('bypassPermissions');
      expect(goesOnInMode(inCodealong, undefined)).toBeUndefined();
    });

    it('asks for the one picked while the place offers it, and for none otherwise', () => {
      const at = (placeNow: 'terminal' | 'codealong' | 'claude-app', picked: string | null, bot?: Session['bot']) => resumeMode({ places, placeNow }, { mode: ran('Bypass'), bot }, picked);
      expect([at('terminal', null)?.now?.id, at('terminal', null)?.asked]).toEqual(['auto', null]);
      expect([at('terminal', 'default')?.now?.id, at('terminal', 'default')?.asked]).toEqual(['default', 'default']);
      expect([at('terminal', 'agent-full-access')?.now?.id, at('terminal', 'agent-full-access')?.asked]).toEqual(['auto', null]);
      expect(at('claude-app', 'default')).toBeNull();
      // A bot that asks first asks whatever mode it’s in.
      expect(at('terminal', 'default', { id: 'b1', slug: 'triage', name: 'Triage', n: 1, current: true, paused: false, asksFirst: true })).toBeNull();
      const c = { placeNow: 'terminal' as const, modelNow: null, effortNow: null };
      expect(resumeIn(c, 'plan')).toEqual({ place: 'terminal', model: null, effort: null, mode: 'plan' });
      expect(resumeIn(c, null)).toEqual({ place: 'terminal', model: null, effort: null });
    });
  });

  it('offers a session on another machine no app there, and keeps where it went on apart', () => {
    expect(resumeChoice(farAccount(claude), [], none, undefined).places.map((p) => p.place)).toEqual(['terminal', 'background', 'codealong']);
    expect([resumedAs('claude', null), resumedAs('claude', 'mini')]).toEqual(['claude', '@mini:claude']);
  });

  it('goes on in the Codex app on the thread’s own model, which a start there takes', () => {
    const codexApp = { place: 'codex-app' as const, label: 'Codex app' };
    const levels = [
      { id: 'high', label: 'High' },
      { id: 'ultra', label: 'Ultra' },
    ];
    const codex = fx.startAccount({ name: 'codex', harness: 'codex', places: [codexApp, ghostty], resumes: ['codex-app', 'terminal'], defaultModel: 'gpt-6-astra', models: [{ id: 'gpt-6-sol', label: 'GPT-6-Sol' }], efforts: levels });
    const sol = { agent: agentId('codex', 'gpt-6-sol'), effort: 'ultra', place: 'codex-app' as const };
    const c = resumeChoice(codex, [], sol, undefined);
    expect(c.places.map((p) => p.place)).toEqual(['terminal']);
    expect(resumeIn(c)).toEqual({ place: 'terminal', model: 'gpt-6-sol', effort: 'ultra' });
    const started = startChoice([codex], [], [], null, agentOptions([codex], [], null), 'codex', { ...sol, newWorktree: false }, () => undefined);
    expect([started.places.map((p) => p.place), started.placeNow, started.modelNow, started.effortNow, started.effortWord]).toEqual([['codex-app', 'terminal'], 'codex-app', 'gpt-6-sol', 'ultra', 'Ultra']);
  });

  it('filters offered efforts against the thread’s model for Codealong resumes and the account default for terminal resumes', () => {
    const codexEfforts = [
      { id: 'low', label: 'Low' },
      { id: 'medium', label: 'Medium' },
      { id: 'high', label: 'High' },
      { id: 'xhigh', label: 'Extra high' },
      { id: 'max', label: 'Max' },
      { id: 'ultra', label: 'Ultra' },
      { id: 'persistent', label: 'Persistent' },
    ];
    const codexModels = [
      { id: 'gpt-6.3-astra', label: 'GPT-6.3 Astra', efforts: ['low', 'medium', 'high', 'xhigh', 'max', 'ultra', 'persistent'] },
      { id: 'gpt-6-luna', label: 'GPT-6 Luna', efforts: ['low', 'medium', 'high', 'xhigh', 'max'] },
    ];
    // Account defaults to Luna, thread is on Astra: Codealong resume keeps Astra and offers Persistent,
    // while switching back to a terminal falls back to Luna and drops Persistent.
    const lunaDefault = fx.startAccount({
      name: 'codex',
      harness: 'codex',
      places: [ghostty, codealong],
      resumes: ['terminal', 'codealong'],
      defaultModel: 'gpt-6-luna',
      models: codexModels,
      efforts: codexEfforts,
    });
    const persistentPick = { agent: null, effort: 'persistent', place: null };
    const astraInCodealong = resumeChoice(lunaDefault, [], persistentPick, undefined, 'gpt-6.3-astra');
    expect([astraInCodealong.placeNow, astraInCodealong.effortModel, astraInCodealong.efforts.map((e) => e.id), astraInCodealong.effortNow, astraInCodealong.effortShown, astraInCodealong.effortWord]).toEqual([
      'codealong',
      'gpt-6.3-astra',
      ['low', 'medium', 'high', 'xhigh', 'max', 'ultra', 'persistent'],
      'persistent',
      'persistent',
      'Persistent',
    ]);
    const switchedToTerminal = resumeChoice(lunaDefault, [], withResumePlace(persistentPick, 'terminal'), 'codealong', 'gpt-6.3-astra');
    expect([switchedToTerminal.placeNow, switchedToTerminal.effortModel, switchedToTerminal.efforts.map((e) => e.id), switchedToTerminal.effortNow, switchedToTerminal.effortShown]).toEqual([
      'terminal',
      'gpt-6-luna',
      ['low', 'medium', 'high', 'xhigh', 'max'],
      null,
      null,
    ]);

    // Reverse: account defaults to Astra, thread is on Luna. Codealong resume hides Persistent until
    // an explicit Astra override or a terminal resume (which uses the account default Astra) is chosen.
    const astraDefault = { ...lunaDefault, defaultModel: 'gpt-6.3-astra' };
    const lunaInCodealong = resumeChoice(astraDefault, [], persistentPick, undefined, 'gpt-6-luna');
    expect([lunaInCodealong.placeNow, lunaInCodealong.effortModel, lunaInCodealong.efforts.map((e) => e.id), lunaInCodealong.effortNow, lunaInCodealong.effortShown]).toEqual([
      'codealong',
      'gpt-6-luna',
      ['low', 'medium', 'high', 'xhigh', 'max'],
      null,
      null,
    ]);
    const lunaToTerminal = resumeChoice(astraDefault, [], withResumePlace(persistentPick, 'terminal'), 'codealong', 'gpt-6-luna');
    expect([lunaToTerminal.placeNow, lunaToTerminal.effortModel, lunaToTerminal.effortNow, lunaToTerminal.effortShown]).toEqual(['terminal', 'gpt-6.3-astra', 'persistent', 'persistent']);
    const explicitAstra = resumeChoice(astraDefault, [], { agent: agentId('codex', 'gpt-6.3-astra'), effort: 'persistent', place: 'codealong' }, undefined, 'gpt-6-luna');
    expect([explicitAstra.placeNow, explicitAstra.effortModel, explicitAstra.effortNow, explicitAstra.effortShown]).toEqual(['codealong', 'gpt-6.3-astra', 'persistent', 'persistent']);
  });

  it('offers the chosen account’s own effort levels, and asks none of them for a level it doesn’t take', () => {
    const codex = fx.startAccount({ name: 'codex', harness: 'codex', places: [ghostty], models: [{ id: 'gpt-6-sol', label: 'GPT-6-Sol' }], efforts: [{ id: 'ultra', label: 'Ultra' }] });
    const accounts = [claude, codex];
    const pickOf = (agent: string) => startChoice(accounts, [], efforts, null, agentOptions(accounts, [], null), 'claude', { agent, effort: 'ultra', place: 'terminal', newWorktree: false }, () => undefined);
    expect([pickOf(agentId('codex', null)).efforts, pickOf(agentId('codex', null)).effortNow]).toEqual([[{ id: 'ultra', label: 'Ultra' }], 'ultra']);
    expect([pickOf(agentId('claude', 'opus')).efforts, pickOf(agentId('claude', 'opus')).effortNow]).toEqual([efforts, null]);
    // An account Codex hasn't run in lists no models yet, and still takes a level.
    const unlisted = { ...codex, models: [] };
    const c = startChoice([unlisted], [], [], null, agentOptions([unlisted], [], null), 'codex', { agent: agentId('codex', null), effort: 'ultra', place: 'terminal', newWorktree: false }, () => undefined);
    expect([c.takesAModel, c.effortNow, resumeIn(c)]).toEqual([false, 'ultra', { place: 'terminal', model: null, effort: 'ultra' }]);
  });

  it('says what a send to it does', () => {
    expect(resumeWords('terminal', 'Ghostty')).toBe('this resumes it in Ghostty');
    expect(resumeWords('background', 'Ghostty')).toBe('this resumes it in the background');
    expect(resumeWords('background', 'Ghostty', true)).toBe('this resumes it in Ghostty, behind your windows');
    expect(resumeWords('claude-app', 'Ghostty')).toBe('the Claude app opens it with this on the clipboard');
    expect(resumeWords('codealong', 'Ghostty')).toBe('Codealong runs it from now on');
  });

  it('remembers where each account’s sessions went on', () => {
    const items = new Map<string, string>();
    vi.stubGlobal('window', { localStorage: { getItem: (k: string) => items.get(k) ?? null, setItem: (k: string, v: string) => void items.set(k, v), removeItem: (k: string) => void items.delete(k) } });
    expect(resumedIn('claude')).toBeUndefined();
    rememberResumed('claude', 'background');
    rememberResumed('codex', 'codealong');
    expect([resumedIn('claude'), resumedIn('codex')]).toEqual(['background', 'codealong']);
    // The way it's written never changes, or what people chose is lost with an update.
    expect(items.get('codealong.resumed')).toBe('{"claude":"background","codex":"codealong"}');
    items.set('codealong.resumed', '{"claude":"moon"}');
    expect(resumedIn('claude')).toBeUndefined();
    vi.unstubAllGlobals();
  });
});

describe('routing groups', () => {

  it('offers routing groups in the agent menu and resolves them in startChoice, filtering out app places when a group sets a model', () => {
    const models = [{ id: 'opus', label: 'Opus' }];
    const accounts = [
      fx.startAccount({ name: 'claude', places: [claudeApp, ghostty], chosen: 'claude-app', models }),
      fx.startAccount({ name: 'codex', harness: 'codex', places: [codexApp] }),
    ];
    const groups: RoutingGroup[] = [
      {
        name: 'reviewers',
        strategy: 'alternate-harness',
        members: [{ account: 'claude', model: 'opus' }, { account: 'codex', model: '' }],
        picks: [{ account: 'claude', reason: 'first', resetsAt: null, model: 'opus' }, { account: 'codex', reason: 'first', resetsAt: null }],
      },
    ];
    const pick = autoPick(accounts, groups[0].picks ?? []);
    expect(pick).toMatchObject({ account: 'claude', model: 'opus' });
    const opts = agentOptions(accounts, models, pick, groups);
    expect(opts.slice(0, 2)).toEqual([
      { id: AUTO, choice: AUTO, model: null },
      { id: 'reviewers', choice: 'reviewers', model: null },
    ]);
    expect(groupOptionWords(groups[0], pick!, accounts, models, NOW)).toEqual({
      text: 'reviewers',
      also: 'claude Claude Code opus Opus',
      detail: 'claude · Opus',
      why: 'alternates harnesses',
    });
    const c = startChoice(accounts, models, [], pick, opts, 'reviewers', { agent: agentId('reviewers', null, groups), effort: null, place: null, newWorktree: false }, () => undefined, groups);
    expect([c.choice, c.account, c.placeNow, c.modelNow, c.startsOn, c.modelShown]).toEqual(['reviewers', 'claude', 'terminal', 'opus', 'opus', 'Opus']);
    // The start says who picked its account, and nothing where you did.
    expect([pickedBy(c), pickedBy({ autoFor: true, choice: AUTO }), pickedBy({ autoFor: false, choice: 'claude' })]).toEqual(['reviewers', AUTO, undefined]);
  });

  // start.rs's a_group_member_starts_on_its_model_and_effort_else_autos_and_the_accounts tests the pick.
  it('starts a group’s member at the effort it names, unless another is picked', () => {
    const efforts = [{ id: 'high', label: 'High' }, { id: 'max', label: 'Max' }];
    const accounts = [fx.startAccount({ name: 'claude', places: [claudeApp, ghostty], defaultModel: 'opus', models: [{ id: 'opus', label: 'Opus' }], efforts })];
    const groups: RoutingGroup[] = [{ name: 'deep', strategy: 'fallback', members: [{ account: 'claude', effort: 'max' }], picks: [{ account: 'claude', reason: 'first', resetsAt: null, effort: 'max' }] }];
    const opts = agentOptions(accounts, [], null, groups);
    const started = (effort: string | null) => startChoice(accounts, [], efforts, null, opts, 'deep', { agent: 'deep', effort, place: null, newWorktree: false }, () => undefined, groups);
    // An effort keeps it to the places that take one.
    expect([started(null).effortNow, started(null).effortWord, started(null).placeNow, started(null).effortShown]).toEqual(['max', 'Max', 'terminal', 'max']);
    expect(started('high').effortNow).toBe('high');
    // Default picked is the account's own, not the member's.
    expect([started(OWN_EFFORT).effortNow, started(OWN_EFFORT).effortShown]).toEqual([null, null]);
  });

  it('resolves a routing group member’s effort to the nearest level its model supports while keeping Default distinct', () => {
    const codexEfforts = [
      { id: 'low', label: 'Low' },
      { id: 'medium', label: 'Medium' },
      { id: 'high', label: 'High' },
      { id: 'xhigh', label: 'Extra high' },
      { id: 'max', label: 'Max' },
      { id: 'ultra', label: 'Ultra' },
      { id: 'persistent', label: 'Persistent' },
    ];
    const codexModels = [
      { id: 'gpt-6.3-astra', label: 'GPT-6.3 Astra', efforts: ['low', 'medium', 'high', 'xhigh', 'max', 'ultra', 'persistent'] },
      { id: 'gpt-6-luna', label: 'GPT-6 Luna', efforts: ['low', 'medium', 'high', 'xhigh', 'max'] },
    ];
    const codex = fx.startAccount({
      name: 'codex',
      harness: 'codex',
      places: [ghostty],
      defaultModel: 'gpt-6-luna',
      defaultEffort: 'low',
      defaultEffortFrom: 'account',
      models: codexModels,
      efforts: codexEfforts,
    });
    const groups: RoutingGroup[] = [{ name: 'deep-luna', strategy: 'fallback', members: [{ account: 'codex', model: 'gpt-6-luna', effort: 'ultra' }], picks: [{ account: 'codex', reason: 'first', resetsAt: null, model: 'gpt-6-luna', effort: 'ultra' }] }];
    const opts = agentOptions([codex], [], null, groups);
    const chooseGroup = (effort: string | null) => startChoice([codex], [], codexEfforts, null, opts, 'deep-luna', { agent: 'deep-luna', effort, place: null, newWorktree: false }, () => undefined, groups);

    // Ultra isn't on Luna, so it resolves to Max (matching nearest_effort) instead of dropping to account default Low.
    const resolved = chooseGroup(null);
    expect([resolved.modelNow, resolved.efforts.map((e) => e.id), resolved.effortNow, resolved.effortShown, resolved.effortWord]).toEqual([
      'gpt-6-luna',
      ['low', 'medium', 'high', 'xhigh', 'max'],
      'max',
      'max',
      'Max',
    ]);
    // Explicit Default still clears the member's effort so the account's own default takes over.
    const explicitDefault = chooseGroup(OWN_EFFORT);
    expect([explicitDefault.effortNow, explicitDefault.effortShown, explicitDefault.effortWord]).toEqual([null, null, null]);
    expect(chooseGroup('high').effortNow).toBe('high');
  });
});

