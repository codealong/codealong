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
  autoModel,
  autoOptionWords,
  autoPick,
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
  modelMeter,
  modelName,
  modelWords,
  nearestEffort,
  newSessionPlaces,
  newWorktreeTitle,
  onCommandLine,
  onModelWords,
  OWN_EFFORT,
  parseAgent,
  pickFromGroup,
  placeNote,
  placeStep,
  placesFor,
  placeTakesModel,
  preferredNames,
  resumeAccount,
  resumeChoice,
  resumedIn,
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
  takesModel,
  withGroupRenamed,
  withLists,
  withChosen,
  withResumePlace,
  worktreeMaker,
  type AutoPick,
  type StartPicks,
  type StartPlan,
} from './start';
import * as fx from './testing/fixtures';
import type { Meter, RoutingGroup, StartAccount, Usage } from './types';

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
const HOUR = 3_600_000;

function meter(key: string, percent: number, resetsAt: number | null = null): Meter {
  return fx.meter({ key, percent, resetsAt, severity: percent >= 90 ? 'critical' : 'normal' });
}

/** An account's 5-hour and weekly use, and in how many hours its week resets. */
function usage(account: string, session: number, week: number, weekResetsIn: number | null = 5 * 24, extra: Partial<Usage> = {}): Usage {
  return fx.usage({
    account,
    harness: account.startsWith('codex') ? 'codex' : 'claude',
    meters: [meter('session', session, NOW + 2 * HOUR), meter('week', week, weekResetsIn === null ? null : NOW + weekResetsIn * HOUR)],
    asOf: NOW,
    ...extra,
  });
}

const pick = (u: Usage[], accounts = ACCOUNTS) => autoPick(accounts, u, NOW);

// start.rs's auto_pick tests the same cases.
describe('Auto', () => {
  it('spends the week that resets soonest, so its room is the first used', () => {
    // claude2 has less room, but its week resets first.
    expect(pick([usage('claude', 10, 20, 100), usage('claude2', 30, 70, 90)])).toEqual({ account: 'claude2', reason: 'reset', resetsAt: NOW + 90 * HOUR });
    expect(pick([usage('claude', 10, 20, 40), usage('claude2', 30, 70, 6)])?.account).toBe('claude2');
    // A week that hasn't started has nothing to lose.
    expect(pick([usage('claude', 10, 20, 100), usage('claude2', 0, 0, null)])?.account).toBe('claude');
  });

  it('ignores non-weekly per-model window resets across Antigravity, Codex, and Cursor', () => {
    const accounts: StartAccount[] = [
      ACCOUNTS[0],
      { name: 'antigravity', harness: 'antigravity', places: [ghostty], chosen: null, unavailable: null, defaultModel: null },
      { name: 'codex', harness: 'codex', places: [ghostty], chosen: null, unavailable: null, defaultModel: null },
      { name: 'codex2', harness: 'codex', places: [ghostty], chosen: null, unavailable: null, defaultModel: null },
      { name: 'cursor', harness: 'cursor', places: [ghostty], chosen: null, unavailable: null, defaultModel: null },
    ];
    const personal: RoutingGroup = { name: 'personal', strategy: 'usage', members: [{ account: 'claude', model: '' }, { account: 'antigravity', model: '' }] };
    const ag = (weekH: number, fiveHPct: number, fiveH: number): Usage =>
      fx.usage({
        account: 'antigravity',
        harness: 'antigravity',
        meters: [
          { ...meter('model:Gemini', 28, NOW + weekH * HOUR), window: 'Weekly, Gemini models', model: 'Gemini' },
          { ...meter('model:Gemini:5h', fiveHPct, NOW + fiveH * HOUR), window: '5h, Gemini models', model: 'Gemini' },
        ],
      });
    const claude = usage('claude', 10, 58, 8);
    // Claude's week resets in 8h vs Antigravity's week in 25h; Antigravity's 4h 5h window doesn't beat it.
    expect(autoPick(accounts, [claude, ag(25, 2, 4)], NOW, null, personal)).toEqual({ account: 'claude', reason: 'reset', resetsAt: NOW + 8 * HOUR, model: null, effort: null });
    // When Antigravity's weekly meter really resets sooner (6h), it wins with the weekly reset, not the 4h 5h reset.
    expect(autoPick(accounts, [claude, ag(6, 2, 4)], NOW, null, personal)).toEqual({ account: 'antigravity', reason: 'reset', resetsAt: NOW + 6 * HOUR, model: null, effort: null });
    // The 5h meter still counts toward fullness / near-limit.
    expect(autoPick(accounts, [claude, ag(6, 95, 4)], NOW, null, personal)).toEqual({ account: 'claude', reason: 'reset', resetsAt: NOW + 8 * HOUR, model: null, effort: null });

    // Codex: a 5h Spark window resetting in 1h must not beat another account's 24h weekly reset,
    // while a near-limit 5h Spark window still disqualifies the account.
    const codexGroup: RoutingGroup = { name: 'codex-group', strategy: 'usage', members: [{ account: 'codex', model: '' }, { account: 'codex2', model: '' }] };
    const codexSpark = (weekH: number, sparkWin: string, sparkPct: number, sparkH: number): Usage =>
      fx.usage({
        account: 'codex',
        harness: 'codex',
        meters: [
          { ...meter('week', 20, NOW + weekH * HOUR), window: 'Weekly' },
          { ...meter('model:GPT-5.3-Codex-Spark', sparkPct, NOW + sparkH * HOUR), window: sparkWin, model: 'GPT-5.3-Codex-Spark' },
        ],
      });
    const codexSoon = usage('codex2', 10, 30, 24);
    expect(autoPick(accounts, [codexSpark(72, '5h window, GPT-5.3-Codex-Spark only', 15, 1), codexSoon], NOW, null, codexGroup)).toEqual({
      account: 'codex2',
      reason: 'reset',
      resetsAt: NOW + 24 * HOUR,
      model: null,
      effort: null,
    });
    expect(autoPick(accounts, [codexSpark(72, 'Weekly, GPT-5.3-Codex-Spark only', 15, 12), codexSoon], NOW, null, codexGroup)).toEqual({
      account: 'codex',
      reason: 'reset',
      resetsAt: NOW + 12 * HOUR,
      model: null,
      effort: null,
    });
    expect(autoPick(accounts, [codexSpark(12, '5h window, GPT-5.3-Codex-Spark only', 95, 1), codexSoon], NOW, null, codexGroup)).toEqual({
      account: 'codex2',
      reason: 'reset',
      resetsAt: NOW + 24 * HOUR,
      model: null,
      effort: null,
    });

    // Cursor: monthly billing limits don't beat a weekly reset, while still counting toward room and caps.
    const cursorGroup: RoutingGroup = { name: 'cursor-group', strategy: 'usage', members: [{ account: 'claude', model: '' }, { account: 'cursor', model: '' }] };
    const cursorUsage = (pct: number, resetsH: number): Usage =>
      fx.usage({
        account: 'cursor',
        harness: 'cursor',
        meters: [
          { ...meter('model:Cursor', 0, NOW + resetsH * HOUR), window: 'Monthly, Cursor models (Auto, Composer and Cursor Grok)', model: 'Cursor' },
          { ...meter('model:Other', pct, NOW + resetsH * HOUR), window: 'Monthly, other models', model: 'Other' },
        ],
      });
    expect(autoPick(accounts, [claude, cursorUsage(20, 4)], NOW, null, cursorGroup)).toEqual({ account: 'claude', reason: 'reset', resetsAt: NOW + 8 * HOUR, model: null, effort: null });
    expect(autoPick(accounts, [usage('claude', 10, 50, null), cursorUsage(20, 4)], NOW, null, cursorGroup)).toEqual({ account: 'cursor', reason: 'room', resetsAt: null, model: null, effort: null });
    expect(autoPick(accounts, [usage('claude', 10, 50, null), cursorUsage(95, 4)], NOW, null, cursorGroup)).toEqual({ account: 'claude', reason: 'room', resetsAt: null, model: null, effort: null });
  });

  it('leaves the last room before a reset to the sessions already running there', () => {
    // At 85% of a limit, its 5-hour one too, claude2's week resetting first no longer counts:
    // claude's is the next.
    expect(pick([usage('claude', 10, 20, 100), usage('claude2', 30, 85, 6)])).toEqual({ account: 'claude', reason: 'reset', resetsAt: NOW + 100 * HOUR });
    expect(pick([usage('claude', 10, 20, 100), usage('claude2', 87, 40, 6)])?.account).toBe('claude');
    expect(pick([usage('claude', 10, 20, 100), usage('claude2', 30, 84, 6)])?.reason).toBe('reset');
    // It still has room, so it's taken when no other account has more.
    expect(pick([usage('claude', 10, 89, 100), usage('claude2', 30, 86, 6)])).toEqual({ account: 'claude2', reason: 'room', resetsAt: null });
  });

  it('without a week under way, starts the account whose fullest limit is least full', () => {
    // claude's fullest limit is 38%, claude2's is 45%: claude has more room, though its 5-hour is fuller.
    expect(pick([usage('claude', 38, 20, null), usage('claude2', 12, 45, null)])).toEqual({ account: 'claude', reason: 'room', resetsAt: null });
  });

  it('passes over an account near a limit while another has room', () => {
    // claude2's week resets soon, but its 5-hour window is nearly used up.
    expect(pick([usage('claude', 10, 20), usage('claude2', 95, 70, 6)])?.account).toBe('claude');
    // When every account is near a limit, the least full.
    expect(pick([usage('claude', 92, 20), usage('claude2', 95, 70, 6), usage('codex', 99, 20)])).toEqual({ account: 'claude', reason: 'room', resetsAt: null });
    // One without numbers may have room.
    expect(pick([usage('claude', 92, 20), usage('claude2', 95, 70, 6)])).toEqual({ account: 'codex', reason: 'first', resetsAt: null });
  });

  it('keeps to the first account’s harness while one has room', () => {
    const codexSoon = usage('codex', 0, 10, 3);
    expect(preferredNames(ACCOUNTS)).toEqual(['claude', 'claude2']);
    expect(pick([usage('claude', 50, 80), usage('claude2', 50, 85), codexSoon])?.account).toBe('claude');
    // Out of room on both: Codex.
    expect(pick([usage('claude', 50, 95), usage('claude2', 91, 85), codexSoon])).toEqual({ account: 'codex', reason: 'reset', resetsAt: NOW + 3 * HOUR });
    // An account of the first harness without numbers yet still goes first.
    expect(pick([codexSoon])).toEqual({ account: 'claude', reason: 'first', resetsAt: null });
  });

  it('passes over signed-out accounts', () => {
    expect(pick([usage('claude', 0, 0, null, { meters: [], needsSignIn: true }), usage('claude2', 80, 20)])?.account).toBe('claude2');
    expect(pick([usage('claude', 20, 20, 3, { needsSignIn: true }), usage('claude2', 80, 20)])?.account).toBe('claude2');
    expect(pick([])).toEqual({ account: 'claude', reason: 'first', resetsAt: null });
  });

  it('counts only the limits the chosen model spends', () => {
    const fable = (percent: number, resetsIn: number): Meter => ({ ...meter('model:Fable', percent, NOW + resetsIn * HOUR), model: 'Fable' });
    // claude is out of Fable, and its week resets first.
    const u = [usage('claude', 10, 40, 24, { meters: [...usage('claude', 10, 40, 24).meters, fable(100, 24)] }), usage('claude2', 20, 50)];
    expect(autoPick(ACCOUNTS, u, NOW, 'opus')).toEqual({ account: 'claude', reason: 'reset', resetsAt: NOW + 24 * HOUR });
    expect(autoPick(ACCOUNTS, u, NOW, 'opus[1m]')?.account).toBe('claude');
    expect(autoPick(ACCOUNTS, u, NOW, 'opusplan')?.account).toBe('claude');
    // On Fable, or a model that could be Fable, its Fable limit rules it out.
    expect(autoPick(ACCOUNTS, u, NOW, 'fable')?.account).toBe('claude2');
    expect(autoPick(ACCOUNTS, u, NOW, 'best')?.account).toBe('claude2');
    expect(autoPick(ACCOUNTS, u, NOW)?.account).toBe('claude2');
    // Without a model, each account's own default decides.
    const opusDefault = ACCOUNTS.map((a) => (a.name === 'claude' ? { ...a, defaultModel: 'claude-opus-5-5' } : a));
    expect(autoPick(opusDefault, u, NOW)?.account).toBe('claude');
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

  it('asked for a model, considers the accounts whose command line takes it', () => {
    const other: StartAccount = { name: 'agy', harness: 'antigravity', places: [ghostty], chosen: null, unavailable: null, defaultModel: null, models: [{ id: 'gemini-pro', label: 'Gemini Pro' }] };
    // Another harness takes only the models it lists; Claude Code takes any model's name.
    expect(autoPick([other], [], NOW, 'gemini-pro')?.account).toBe('agy');
    expect(autoPick([other], [], NOW, 'opus')).toBeNull();
    expect(autoPick(ACCOUNTS, [], NOW, 'claude-opus-5-5')?.account).toBe('claude');
  });

  it('is only offered with more than one account that can start sessions', () => {
    const can = (a: StartAccount) => a;
    const cant = (a: StartAccount) => ({ ...a, places: [], unavailable: 'no' });
    const lone = [can(ACCOUNTS[0]), cant(ACCOUNTS[1]), cant(ACCOUNTS[2])];
    expect(choices(lone, pick([], lone))).toEqual(['claude', 'claude2', 'codex']);
    expect(choices(ACCOUNTS, pick([]))).toEqual([AUTO, 'claude', 'claude2', 'codex']);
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
    const groups: RoutingGroup[] = [
      { name: 'personal', strategy: 'usage', members: [{ account: 'claude', model: '' }] },
      { name: 'work', strategy: 'usage', members: [{ account: 'claude2', model: '' }] },
    ];
    const group = (name: string) => groups.find((g) => g.name === name) ?? null;
    expect(autoPick(ACCOUNTS, [], NOW, null, group(autoGroupIn(options, 'Northwind')))?.account).toBe('claude2');
    expect(autoPick(ACCOUNTS, [], NOW, null, group(autoGroupIn(options, 'Atlas')))?.account).toBe('claude');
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
    expect(keepPlaceFor(AUTO, ACCOUNTS, 'terminal')).toEqual(['claude', 'claude2']);
    expect(keepPlaceFor(AUTO, ACCOUNTS, 'claude-app')).toEqual(['claude']);
    expect(keepPlaceFor(AUTO, [...ACCOUNTS].reverse(), 'codex-app')).toEqual(['codex']);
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
    expect(agentOptions(ACCOUNTS, MODELS, pick([])).map((o) => o.id)).toEqual([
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

  it('knows which per-model limit a model counts against', () => {
    expect(modelFamily('claude-fable-5-1[1m]')).toBe('fable');
    expect(modelFamily('opusplan')).toBe('opus');
    expect(modelFamily(null)).toBeNull();
    const u = usage('claude', 10, 20, 100, { meters: [meter('week', 20), { ...meter('model:Fable', 95), model: 'Fable' }] });
    expect(modelMeter(u, 'fable[1m]')?.key).toBe('model:Fable');
    expect(modelMeter(u, 'opus')).toBeNull();
  });
});

describe('Auto’s model', () => {
  const fable = (percent: number, opus?: number) =>
    usage('claude', 10, 20, 100, {
      meters: [meter('week', 20), { ...meter('model:Fable', percent), model: 'Fable' }, ...(opus === undefined ? [] : [{ ...meter('model:Opus', opus), model: 'Opus' }])],
    });

  it('is the account’s default while that model has room', () => {
    expect(autoModel('claude-fable-5-1', fable(40))).toEqual({ model: null, spent: null });
    expect(autoModel('opus[1m]', fable(99))).toEqual({ model: null, spent: null });
    expect(autoModel(null, fable(99))).toEqual({ model: null, spent: null });
  });

  it('moves to the best other model once the default’s own limit is nearly used, keeping its context size', () => {
    expect(autoModel('claude-fable-5-1', fable(95)).model).toBe('opus');
    expect(autoModel('claude-fable-5-1[1m]', fable(92)).model).toBe('opus[1m]');
    expect(autoModel('fable', fable(95)).spent?.key).toBe('model:Fable');
    // Opus nearly used too: Sonnet.
    expect(autoModel('fable', fable(95, 96)).model).toBe('sonnet');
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
    const pick = (reason: AutoPick['reason'], resetsAt: number | null = null): AutoPick => ({ account: 'work', reason, resetsAt });
    expect(autoWhy(pick('room'), null, true, NOW)).toBe('preferred accounts are near their limits');
    expect(autoWhy(pick('room'), fx.meter({ label: 'Fable', percent: 91.4 }), false, NOW)).toBe('Fable’s week is 91% used');
    expect(autoWhy(pick('reset', NOW + DAY), null, false, NOW)).toBe(`week resets ${resetsPhrase(NOW + DAY, NOW)}`);
    expect(autoWhy(pick('reset'), null, false, NOW)).toBe('');
    expect(autoWhy(pick('room'), null, false, NOW)).toBe('most room');
    expect(autoWhy(pick('first'), null, false, NOW)).toBe('');
  });

  it('writes the agent menu’s lines', () => {
    const accounts = [fx.startAccount({ name: 'claude', places: [ghostty], defaultModel: 'opus' }), fx.startAccount({ name: 'codex', harness: 'codex', places: [ghostty] })];
    expect(autoOptionWords({ account: 'claude', reason: 'room', resetsAt: null }, accounts, [], models, NOW)).toEqual({ text: 'auto', also: 'claude Claude Code opus Opus', detail: 'claude · Opus', why: 'most room' });
    expect(autoOptionWords({ account: 'codex', reason: 'first', resetsAt: null }, accounts, [], models, NOW)).toEqual({ text: 'auto', also: 'codex Codex', detail: 'codex', why: 'preferred accounts are near their limits' });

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
  const choose = (picks: Partial<StartPicks>, usage: Usage[] = [], lastPlace: (c: string) => 'terminal' | 'background' | undefined = () => undefined) => {
    const pick = autoPick(accounts, usage, NOW);
    return startChoice(accounts, models, efforts, usage, pick, agentOptions(accounts, models, pick), initialChoice(accounts, pick, undefined), { ...none, ...picks }, lastPlace);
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
    expect(choose({ agent: agentId('claude', null) }, [], (c) => (c === 'claude' ? 'background' : undefined)).placeNow).toBe('background');
    expect(choose({ agent: agentId('claude2', null), place: 'claude-app' }).placeNow).toBe('terminal');
  });

  it('asks only where nothing settles it where it last opened', () => {
    const settled = accounts.map((a) => (a.name === 'claude' ? { ...a, chosen: 'claude-app' as const } : a));
    const asked: string[] = [];
    const pick = autoPick(settled, [], NOW);
    const c = startChoice(settled, models, efforts, [], pick, agentOptions(settled, models, pick), 'claude', { ...none, agent: agentId('claude', null) }, (ch) => {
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
    const pick = autoPick([codexAcct], [], NOW);
    const astra = startChoice([codexAcct], codexModels, codexEfforts, [], pick, agentOptions([codexAcct], codexModels, pick), 'codex', { ...none, agent: agentId('codex', 'gpt-6.3-astra'), effort: 'persistent' }, () => undefined);
    expect([astra.efforts.map((e) => e.id), astra.effortNow, astra.effortWord, astra.effortShown]).toEqual([['low', 'medium', 'high', 'xhigh', 'max', 'ultra', 'persistent'], 'persistent', 'Persistent', 'persistent']);
    const luna = startChoice([codexAcct], codexModels, codexEfforts, [], pick, agentOptions([codexAcct], codexModels, pick), 'codex', { ...none, agent: agentId('codex', 'gpt-6-luna'), effort: 'persistent' }, () => undefined);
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
    const pickAg = autoPick(withAg, [], NOW);
    expect(startChoice(withAg, models, efforts, [], pickAg, agentOptions(withAg, models, pickAg), initialChoice(withAg, pickAg, undefined), { ...none, agent: agentId('ag', null), newWorktree: true }, () => undefined)).toMatchObject({
      placeNow: 'terminal',
      makesWorktree: true,
      codealongMakesWorktree: true,
      inNewWorktree: true,
    });
    const older = withAg.map((a) => ({ ...a, codealongWorktree: false }));
    const pickOlder = autoPick(older, [], NOW);
    expect(startChoice(older, models, efforts, [], pickOlder, agentOptions(older, models, pickOlder), initialChoice(older, pickOlder, undefined), { ...none, agent: agentId('ag', null), newWorktree: true }, () => undefined)).toMatchObject({
      makesWorktree: false,
      inNewWorktree: false,
    });
    expect(startChoice(older, models, efforts, [], pickOlder, agentOptions(older, models, pickOlder), initialChoice(older, pickOlder, undefined), { ...none, agent: agentId('claude2', null), place: 'codealong', newWorktree: true }, () => undefined)).toMatchObject({
      makesWorktree: false,
      inNewWorktree: false,
    });
  });

  it('starts Auto on the next model when its own is nearly used, and speaks of that one', () => {
    // Every account is near a limit, so Auto takes the least full, whose own model is nearly used.
    const fable = [fx.usage({ account: 'claude', meters: [fx.meter({ key: 'week', percent: 10 }), fx.meter({ key: 'model:opus', model: 'Opus', percent: 95 })] }), fx.usage({ account: 'claude2', meters: [fx.meter({ key: 'week', percent: 97 })] }), fx.usage({ account: 'codex', meters: [fx.meter({ key: 'week', percent: 99 })] })];
    const c = choose({}, fable);
    expect([c.account, c.modelNow, c.startsOn, c.effortModel]).toEqual(['claude', 'sonnet', 'sonnet', 'sonnet']);
  });
});

describe('a new session switched to another place before it’s sent', () => {
  const background = { place: 'background' as const, label: 'Background' };
  const codealong = { place: 'codealong' as const, label: 'Codealong' };
  const spec = { laneId: 'l1', account: 'claude', place: 'codealong' as const, prompt: '', model: 'haiku', effort: 'high', worktree: false, todos: [] };
  const does = (place: string) => `does ${place}`;
  const everyone = () => 'harness';

  it('offers its account’s places, each the same start there, on no model or effort in an app', () => {
    const places = newSessionPlaces(spec, [codealong, ghostty, background, claudeApp], '/Users/me/projects/northwind', everyone, does);
    expect(places.map((p) => [p.place, p.label, p.spec.place, p.spec.model, p.spec.effort, p.does])).toEqual([
      ['codealong', 'Codealong', 'codealong', 'haiku', 'high', 'does codealong'],
      ['terminal', 'Ghostty', 'terminal', 'haiku', 'high', 'does terminal'],
      ['background', 'Background', 'background', 'haiku', 'high', 'does background'],
      ['claude-app', 'Claude app', 'claude-app', null, null, 'does claude-app'],
    ]);
    expect(places.every((p) => p.spec.laneId === 'l1' && p.spec.account === 'claude')).toBe(true);
  });

  it('leaves out a place where nobody makes the new worktree asked for', () => {
    const account = fx.startAccount({ name: 'claude', worktree: true, codealongWorktree: false });
    const places = newSessionPlaces({ ...spec, worktree: true }, [codealong, ghostty, background, claudeApp], null, (p) => worktreeMaker(account, p), does);
    expect(places.map((p) => p.place)).toEqual(['terminal', 'background']);
    expect(newSessionPlaces(spec, [codealong, claudeApp], null, () => null, does).map((p) => p.place)).toEqual(['codealong', 'claude-app']);
  });

  it('in a checkout its place leaves before changing anything, offers only places that leave it too', () => {
    const main = '/Users/me/projects/northwind';
    const leaving = { ...background, isolatesIn: [main] };
    const places = newSessionPlaces({ ...spec, place: 'background' }, [codealong, ghostty, leaving], main, everyone, does);
    expect(places.map((p) => p.place)).toEqual(['background']);
    // Elsewhere, every place is offered.
    expect(newSessionPlaces({ ...spec, place: 'background' }, [codealong, ghostty, leaving], '/Users/me/projects/atlas', everyone, does).map((p) => p.place)).toEqual(['codealong', 'terminal', 'background']);
    // In a new worktree it never works in that checkout, so every place that makes one is offered.
    expect(newSessionPlaces({ ...spec, place: 'background', worktree: true }, [codealong, ghostty, leaving, claudeApp], main, (p) => p !== 'claude-app', does).map((p) => p.place)).toEqual(['codealong', 'terminal', 'background']);
  });

  it('knows who makes a new worktree where', () => {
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
    const started = startChoice([codex], [], [], [], null, agentOptions([codex], [], null), 'codex', { ...sol, newWorktree: false }, () => undefined);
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
    const pickOf = (agent: string) => startChoice(accounts, [], efforts, [], null, agentOptions(accounts, [], null), 'claude', { agent, effort: 'ultra', place: 'terminal', newWorktree: false }, () => undefined);
    expect([pickOf(agentId('codex', null)).efforts, pickOf(agentId('codex', null)).effortNow]).toEqual([[{ id: 'ultra', label: 'Ultra' }], 'ultra']);
    expect([pickOf(agentId('claude', 'opus')).efforts, pickOf(agentId('claude', 'opus')).effortNow]).toEqual([efforts, null]);
    // An account Codex hasn't run in lists no models yet, and still takes a level.
    const unlisted = { ...codex, models: [] };
    const c = startChoice([unlisted], [], [], [], null, agentOptions([unlisted], [], null), 'codex', { agent: agentId('codex', null), effort: 'ultra', place: 'terminal', newWorktree: false }, () => undefined);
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

describe('usageCap and routing groups', () => {
  it('respects an account’s usageCap and reserves the last 5% before it', () => {
    const capped = ACCOUNTS.map((a) => (a.name === 'claude' ? { ...a, usageCap: 70 } : a));
    // At 72%, claude is past its 70% cap, so Auto picks claude2.
    expect(autoPick(capped, [usage('claude', 10, 72, 24), usage('claude2', 10, 40, 100)], NOW)?.account).toBe('claude2');
    // At 66%, claude is in its last 5% before 70%, so its earlier reset no longer leads.
    expect(autoPick(capped, [usage('claude', 10, 66, 24), usage('claude2', 10, 40, 100)], NOW)?.account).toBe('claude2');
    // At 64%, claude still has room before its reserve and its earlier reset wins.
    expect(autoPick(capped, [usage('claude', 10, 64, 24), usage('claude2', 10, 40, 100)], NOW)?.account).toBe('claude');
    // A usageCap above 90% still treats 91% as having room even when the meter is critical.
    const raised = ACCOUNTS.map((a) => (a.name === 'claude' ? { ...a, usageCap: 98 } : a));
    expect(autoPick(raised, [usage('claude', 10, 91, 24), usage('claude2', 10, 40, 100)], NOW)?.account).toBe('claude');
    // `[routing] buffer` reserves more, or nothing.
    const buffered = (buffer: number) => ACCOUNTS.map((a) => ({ ...a, buffer }));
    expect(autoPick(buffered(20), [usage('claude', 10, 72, 24), usage('claude2', 10, 40, 100)], NOW)?.account).toBe('claude2');
    expect(autoPick(buffered(0), [usage('claude', 10, 89, 24), usage('claude2', 10, 40, 100)], NOW)?.account).toBe('claude');
  });

  // start.rs's a_fallback_group_takes_its_members_in_order_while_they_have_room tests the same cases.
  it('takes a fallback group’s members in order while they have room short of the buffer', () => {
    const accounts = [fx.startAccount({ name: 'claude', places: [ghostty] }), fx.startAccount({ name: 'claude2', places: [ghostty] }), fx.startAccount({ name: 'codex', harness: 'codex', places: [ghostty] })];
    const group: RoutingGroup = { name: 'overflow', strategy: 'fallback', members: [{ account: 'codex' }, { account: 'claude2' }, { account: 'claude' }] };
    const picked = (u: Usage[], accts = accounts, avoid: 'codex' | null = null) => pickFromGroup(group, accts, u, NOW, null, avoid)?.account;
    // The first member, whoever has more room or resets sooner, and whatever ran last.
    const roomy = [usage('codex', 50, 70, 100), usage('claude2', 5, 10, 6), usage('claude', 1, 2, 3)];
    expect(picked(roomy)).toBe('codex');
    // Within 5% of its 90% cap, the next; no numbers yet counts as room.
    const full = [usage('codex', 20, 86, 100), usage('claude', 1, 2, 3)];
    expect(picked(full)).toBe('claude2');
    // A wider buffer moves on sooner, none later.
    const early = [usage('codex', 20, 76, 100), usage('claude2', 5, 10, 6)];
    expect(picked(early)).toBe('codex');
    expect(picked(early, accounts.map((a) => ({ ...a, buffer: 15 })))).toBe('claude2');
    expect(picked(full, accounts.map((a) => ({ ...a, buffer: 0 })))).toBe('codex');
    // Every member within its buffer: the one with the most room, not the first.
    expect(picked([usage('codex', 20, 88, 100), usage('claude2', 10, 87, null), usage('claude', 10, 86, null)])).toBe('claude');
    // Keeping off a harness skips its members and keeps the order of the rest.
    expect(picked(roomy, accounts, 'codex')).toBe('claude2');
    // With no members listed, every account in config order, the first's harness no better than
    // another once all are close.
    const every: RoutingGroup = { ...group, members: [] };
    expect(pickFromGroup(every, accounts, roomy, NOW)?.account).toBe('claude');
    expect(pickFromGroup(every, accounts, [usage('claude', 10, 89, null), usage('claude2', 10, 88, null), usage('codex', 10, 86, null)], NOW)?.account).toBe('codex');
  });

  it('picks from a routing group across strategies, equal member preference, and multi-model members', () => {
    const accounts = [
      fx.startAccount({ name: 'claude', places: [ghostty], models: [{ id: 'opus', label: 'Opus' }, { id: 'sonnet', label: 'Sonnet' }] }),
      fx.startAccount({ name: 'claude2', places: [ghostty], models: [{ id: 'sonnet', label: 'Sonnet' }] }),
      fx.startAccount({ name: 'codex', harness: 'codex', places: [ghostty], models: [{ id: 'gpt-5', label: 'GPT-5' }] }),
    ];
    const usageGroup: RoutingGroup = {
      name: 'fast',
      strategy: 'usage',
      members: [
        { account: 'claude', model: 'opus' },
        { account: 'codex', model: 'gpt-5' },
      ],
    };
    // Explicit group members across harnesses have equal preference: codex wins when it has more room.
    expect(pickFromGroup(usageGroup, accounts, [usage('claude', 10, 80), usage('codex', 10, 20)], NOW)).toMatchObject({
      account: 'codex',
      model: 'gpt-5',
    });

    // Multiple members on the same account preserve the winning member's model.
    const multiModel: RoutingGroup = {
      name: 'models',
      strategy: 'usage',
      members: [
        { account: 'claude', model: 'opus' },
        { account: 'claude', model: 'sonnet' },
      ],
    };
    const perModelUsage = [
      fx.usage({
        account: 'claude',
        meters: [fx.meter({ key: 'week', percent: 20 }), fx.meter({ key: 'model:opus', model: 'Opus', percent: 85 })],
      }),
    ];
    expect(pickFromGroup(multiModel, accounts, perModelUsage, NOW)).toMatchObject({
      account: 'claude',
      model: 'sonnet',
    });

    const altGroup: RoutingGroup = {
      name: 'reviewers',
      strategy: 'alternate-harness',
      members: [{ account: 'claude', model: '' }, { account: 'codex', model: 'gpt-5' }],
    };
    const lanes = [fx.lane({ id: '/r', sessions: [fx.session({ key: 's1', account: 'claude', harness: 'claude', startedAt: NOW - 10 })] })];
    // After a recent Claude session, alternate-harness picks Codex.
    expect(pickFromGroup(altGroup, accounts, [], NOW, null, null, lanes)).toMatchObject({
      account: 'codex',
      model: 'gpt-5',
    });
    expect(pickFromGroup(altGroup, accounts, [], NOW, null, 'claude')).toMatchObject({
      account: 'codex',
      model: 'gpt-5',
    });

    const rrGroup: RoutingGroup = {
      name: 'rr',
      strategy: 'round-robin',
      members: [{ account: 'claude', model: 'opus' }, { account: 'claude2', model: 'sonnet' }],
    };
    expect(pickFromGroup(rrGroup, accounts, [], NOW, null, null, lanes)).toMatchObject({
      account: 'claude2',
      model: 'sonnet',
    });

    // Round-robin across members on the same account with different models rotates by member model.
    const rrSameAcct: RoutingGroup = { ...multiModel, strategy: 'round-robin' };
    const opusLane = [fx.lane({ id: '/r', sessions: [fx.session({ key: 's1', account: 'claude', harness: 'claude', model: 'claude-opus-4-6', startedAt: NOW - 5 })] })];
    expect(pickFromGroup(rrSameAcct, accounts, [], NOW, null, null, opusLane)).toMatchObject({
      account: 'claude',
      model: 'sonnet',
    });
    const sonnetLane = [
      fx.lane({
        id: '/r',
        sessions: [
          fx.session({ key: 's1', account: 'claude', harness: 'claude', model: 'claude-opus-4-6', startedAt: NOW - 10 }),
          fx.session({ key: 's2', account: 'claude', harness: 'claude', model: 'claude-sonnet-4-6', startedAt: NOW - 2 }),
        ],
      }),
    ];
    expect(pickFromGroup(rrSameAcct, accounts, [], NOW, null, null, sonnetLane)).toMatchObject({
      account: 'claude',
      model: 'opus',
    });

    // Remote Mac starts pass lanes scoped to that Mac (with `device` set) and keep rotation history.
    const remoteLanes = [fx.lane({ id: 'abcd1234:/r', device: { short: 'abcd1234', name: 'Studio', color: 'blue', online: true, lastSeen: NOW }, sessions: [fx.session({ key: 's1', account: 'claude', harness: 'claude', startedAt: NOW - 10 })] })];
    expect(pickFromGroup(altGroup, accounts, [], NOW, null, null, remoteLanes)).toMatchObject({
      account: 'codex',
      model: 'gpt-5',
    });
  });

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
      },
    ];
    const pick = autoPick(accounts, [], NOW, null, groups[0]);
    expect(pick).toMatchObject({ account: 'claude', model: 'opus' });
    const opts = agentOptions(accounts, models, pick, groups);
    expect(opts.slice(0, 2)).toEqual([
      { id: AUTO, choice: AUTO, model: null },
      { id: 'reviewers', choice: 'reviewers', model: null },
    ]);
    expect(groupOptionWords(groups[0], pick!, accounts, [], models, NOW)).toEqual({
      text: 'reviewers',
      also: 'claude Claude Code opus Opus',
      detail: 'claude · Opus',
      why: 'alternates harnesses',
    });
    const c = startChoice(accounts, models, [], [], pick, opts, 'reviewers', { agent: agentId('reviewers', null, groups), effort: null, place: null, newWorktree: false }, () => undefined, groups, NOW);
    expect([c.choice, c.account, c.placeNow, c.modelNow, c.startsOn, c.modelShown]).toEqual(['reviewers', 'claude', 'terminal', 'opus', 'opus', 'Opus']);
  });

  // start.rs's a_group_member_starts_on_its_model_and_effort_else_autos_and_the_accounts tests the pick.
  it('starts a group’s member at the effort it names, unless another is picked', () => {
    const efforts = [{ id: 'high', label: 'High' }, { id: 'max', label: 'Max' }];
    const accounts = [fx.startAccount({ name: 'claude', places: [claudeApp, ghostty], defaultModel: 'opus', models: [{ id: 'opus', label: 'Opus' }], efforts })];
    const groups: RoutingGroup[] = [{ name: 'deep', strategy: 'fallback', members: [{ account: 'claude', effort: 'max' }] }];
    expect(pickFromGroup(groups[0], accounts, [], NOW)).toMatchObject({ account: 'claude', model: null, effort: 'max' });
    const opts = agentOptions(accounts, [], null, groups);
    const started = (effort: string | null) => startChoice(accounts, [], efforts, [], null, opts, 'deep', { agent: 'deep', effort, place: null, newWorktree: false }, () => undefined, groups, NOW);
    // An effort keeps it to the places that take one.
    expect([started(null).effortNow, started(null).effortWord, started(null).placeNow, started(null).effortShown]).toEqual(['max', 'Max', 'terminal', 'max']);
    expect(started('high').effortNow).toBe('high');
    // Default picked is the account's own, not the member's.
    expect([started(OWN_EFFORT).effortNow, started(OWN_EFFORT).effortShown]).toEqual([null, null]);
  });

  // start.rs's a_pace_group_balances_burn_rate_short_headroom_and_active_load tests the same cases.
  it('pace routing group balances burn rate, short-window headroom, and active load', () => {
    const accounts = [
      fx.startAccount({ name: 'claude', harness: 'claude', places: [ghostty], models: [{ id: 'opus', label: 'Opus' }, { id: 'sonnet', label: 'Sonnet' }] }),
      fx.startAccount({ name: 'claude2', harness: 'claude', places: [ghostty] }),
      fx.startAccount({ name: 'codex', harness: 'codex', places: [ghostty] }),
      fx.startAccount({ name: 'cursor', harness: 'cursor', places: [ghostty] }),
    ];
    const group: RoutingGroup = {
      name: 'personal',
      strategy: 'pace',
      members: [{ account: 'claude' }, { account: 'claude2' }, { account: 'codex' }],
    };
    const u = (account: string, sessionPct: number, weekPct: number, resetHours: number | null) =>
      fx.usage({
        account,
        meters: [
          fx.meter({ key: 'session', label: '5h', window: '5-hour session', percent: sessionPct }),
          fx.meter({ key: 'week', label: 'Week', window: 'Weekly, all models', percent: weekPct, resetsAt: resetHours == null ? null : NOW + resetHours * HOUR }),
        ],
      });

    // Aligned resets rotate as usage ticks up rather than draining the earlier one to 85%.
    const aligned = [u('codex', 0, 3, 144), u('claude', 0, 0, 146)];
    expect(pickFromGroup(group, accounts, aligned, NOW)).toMatchObject({ account: 'claude', reason: 'pace', resetsAt: NOW + 146 * HOUR });
    expect(pickFromGroup(group, accounts, [u('codex', 0, 3, 144), u('claude', 0, 5, 146)], NOW)?.account).toBe('codex');

    // Expiring-soon account leads on burn rate.
    const expiring = [u('claude2', 20, 39, 4), u('codex', 0, 3, 144), u('claude', 0, 0, 146)];
    expect(pickFromGroup(group, accounts, expiring, NOW)?.account).toBe('claude2');

    // Hot 5h window cools an account down in favor of a cooler sibling.
    expect(pickFromGroup(group, accounts, [u('codex', 0, 3, 144), u('claude', 60, 0, 146)], NOW)?.account).toBe('codex');

    // Active (working) or recently started (<15m) sessions spread burst launches proportionally.
    const spread = [u('claude2', 0, 6, 72), u('claude', 0, 0, 144), u('codex', 0, 0, 144)];
    expect(pickFromGroup(group, accounts, spread, NOW)?.account).toBe('claude2');
    const sC2 = fx.session({ key: 's1', account: 'claude2', harness: 'claude', live: true, status: 'working', startedAt: NOW - 30 * 60_000 });
    expect(pickFromGroup(group, accounts, spread, NOW, null, null, [fx.lane({ id: '/r', sessions: [sC2] })])?.account).toBe('claude');
    const sC1 = fx.session({ key: 's2', account: 'claude', harness: 'claude', live: true, status: 'idle', startedAt: NOW - 5 * 60_000 });
    expect(pickFromGroup(group, accounts, spread, NOW, null, null, [fx.lane({ id: '/r', sessions: [sC2, sC1] })])?.account).toBe('codex');
    const sCx = fx.session({ key: 's3', account: 'codex', harness: 'codex', live: true, status: 'idle', startedAt: NOW - 2 * 60_000 });
    expect(pickFromGroup(group, accounts, spread, NOW, null, null, [fx.lane({ id: '/r', sessions: [sC2, sC1, sCx] })])?.account).toBe('claude2');
    const oldIdle = fx.session({ key: 's4', account: 'claude2', harness: 'claude', live: true, status: 'idle', startedAt: NOW - 20 * 60_000 });
    expect(pickFromGroup(group, accounts, spread, NOW, null, null, [fx.lane({ id: '/r', sessions: [oldIdle] })])?.account).toBe('claude2');

    // Exact ties break by least-recently-started.
    const tied = [u('claude', 0, 0, 144), u('codex', 0, 0, 144)];
    const olderLane = [fx.lane({ id: '/r', sessions: [fx.session({ key: 's5', account: 'claude', harness: 'claude', startedAt: NOW - 60 * 60_000 })] })];
    expect(pickFromGroup(group, accounts, tied, NOW, null, null, olderLane)?.account).toBe('codex');

    // Unstarted rolling weekly pool (resetsAt: null, 0%) assumes 7d and enters rotation.
    const unstarted = fx.usage({ account: 'codex', harness: 'codex', meters: [fx.meter({ key: 'week', label: 'Week', window: 'Weekly', percent: 0, resetsAt: null })] });
    expect(pickFromGroup(group, accounts, [u('claude', 0, 20, 150), unstarted], NOW)?.account).toBe('codex');

    // Monthly limits (Cursor) yield early in the month and surge in their final days.
    const withCursor: RoutingGroup = { ...group, members: [{ account: 'claude' }, { account: 'cursor' }] };
    const monthly = (hours: number) =>
      fx.usage({
        account: 'cursor',
        harness: 'cursor',
        meters: [fx.meter({ key: 'model:Cursor', label: 'Cursor', window: 'Monthly, Cursor models', model: 'Cursor', percent: 0, resetsAt: NOW + hours * HOUR })],
      });
    expect(pickFromGroup(withCursor, accounts, [u('claude', 0, 0, 144), monthly(16 * 24)], NOW)?.account).toBe('claude');
    expect(pickFromGroup(withCursor, accounts, [u('claude', 0, 0, 144), monthly(48)], NOW)?.account).toBe('cursor');

    // Buffer and cap protection: clear members lead, then unmeasured; once all are in buffer, least-full wins.
    expect(pickFromGroup(group, accounts, [u('claude2', 0, 86, 4), u('claude', 0, 50, 144)], NOW)?.account).toBe('claude');
    expect(pickFromGroup(group, accounts, [u('claude2', 0, 88, 4), u('claude', 0, 86, 144)], NOW)).toMatchObject({ account: 'codex', reason: 'first' });
    expect(pickFromGroup(group, accounts, [u('claude2', 0, 88, 4), u('claude', 0, 86, 144), u('codex', 0, 89, 144)], NOW)).toMatchObject({ account: 'claude', reason: 'room' });

    // Empty members paces across all enabled accounts equally.
    const every: RoutingGroup = { ...group, members: [] };
    expect(pickFromGroup(every, accounts, [u('claude', 0, 30, 144), u('claude2', 0, 30, 144), u('codex', 0, 0, 144)], NOW)?.account).toBe('codex');

    // Multi-model members on the same account isolate active load to their own model.
    const multi: RoutingGroup = { ...group, members: [{ account: 'claude', model: 'opus' }, { account: 'claude', model: 'sonnet' }] };
    const opusWorking = [fx.lane({ id: '/r', sessions: [fx.session({ key: 'op', account: 'claude', harness: 'claude', model: 'claude-opus-5-5', live: true, status: 'working', startedAt: NOW - 2 * 60_000 })] })];
    expect(pickFromGroup(multi, accounts, [u('claude', 0, 10, 144)], NOW, null, null, opusWorking)?.model).toBe('sonnet');

    // Independently resetting weekly and per-model meters stay paired: 80% weekly (150h) + 5% Fable (1h)
    // is bounded by the weekly rate rather than 10%/hr.
    const splitResets = fx.usage({
      account: 'claude',
      meters: [
        fx.meter({ key: 'week', label: 'Week', window: 'Weekly, all models', percent: 80, resetsAt: NOW + 150 * HOUR }),
        fx.meter({ key: 'model:Fable', label: 'Fable', window: 'Weekly, Fable only', model: 'Fable', percent: 5, resetsAt: NOW + HOUR }),
      ],
    });
    const withFable: RoutingGroup = { ...group, members: [{ account: 'claude', model: 'fable' }, { account: 'codex' }] };
    expect(pickFromGroup(withFable, accounts, [splitResets, u('codex', 0, 15, 24)], NOW)?.account).toBe('codex');
    // Unstarted 0% per-model pool alongside an expiring pool doesn't mask the expiring pool.
    const agLike = fx.usage({
      account: 'codex',
      harness: 'codex',
      meters: [
        fx.meter({ key: 'model:Gemini', label: 'Gemini', window: 'Weekly, Gemini models', model: 'Gemini', percent: 39, resetsAt: NOW + 4 * HOUR }),
        fx.meter({ key: 'model:Claude & GPT', label: 'Claude & GPT', window: 'Weekly, Claude & GPT models', model: 'Claude & GPT', percent: 0, resetsAt: null }),
      ],
    });
    expect(pickFromGroup(group, accounts, [u('claude', 0, 0, 144), agLike], NOW)?.account).toBe('codex');

    // Overlapping model names on one account (`gpt-5.4` vs `gpt-5.4-mini`) don't double-charge one session.
    const overlapping: RoutingGroup = { ...group, members: [{ account: 'claude', model: 'gpt-5.4' }, { account: 'claude', model: 'gpt-5.4-mini' }] };
    const sBase = fx.session({ key: 'g1', account: 'claude', harness: 'claude', model: 'gpt-5.4', live: true, status: 'working', startedAt: NOW - 2 * 60_000 });
    expect(pickFromGroup(overlapping, accounts, [u('claude', 0, 10, 144)], NOW, null, null, [fx.lane({ id: '/r', sessions: [sBase] })])?.model).toBe('gpt-5.4-mini');
    const sMini = fx.session({ key: 'g2', account: 'claude', harness: 'claude', model: 'gpt-5.4-mini', live: true, status: 'working', startedAt: NOW - 60_000 });
    expect(pickFromGroup(overlapping, accounts, [u('claude', 0, 10, 144)], NOW, null, null, [fx.lane({ id: '/r', sessions: [sBase, sMini] })])?.model).toBe('gpt-5.4');

    // `avoid` keeps off the author's harness.
    expect(pickFromGroup(group, accounts, expiring, NOW, null, 'claude')?.account).toBe('codex');

    // The menu's lines say pace with its reset time on hover, even on a non-first harness via Auto.
    const picked = pickFromGroup(group, accounts, aligned, NOW)!;
    expect(groupOptionWords(group, picked, accounts, aligned, [], NOW).why).toContain('paced · resets');
    const codexPick = pickFromGroup(group, accounts, [u('codex', 0, 3, 144), u('claude', 0, 5, 146)], NOW)!;
    expect(autoOptionWords(codexPick, accounts, [u('codex', 0, 3, 144), u('claude', 0, 5, 146)], [], NOW).why).toContain('paced · resets');
  });

  // start.rs's a_member_with_no_model_counts_its_default_models_limits tests the same cases.
  it('a member with no model counts its default model’s limits', () => {
    // Antigravity's Gemini week, barely used and ending tomorrow, isn't held to its Claude & GPT week,
    // which a start on a Gemini default never spends. With no default known, every pool counts.
    const agy = (defaultModel: string | null) => fx.startAccount({ name: 'agy', harness: 'antigravity', places: [ghostty], defaultModel });
    const accounts = (defaultModel: string | null) => [agy(defaultModel), fx.startAccount({ name: 'claude', places: [ghostty] })];
    const pools = (gemini: number, claudeGpt: number) =>
      fx.usage({
        account: 'agy',
        harness: 'antigravity',
        meters: [
          { ...meter('model:Gemini', gemini, NOW + 26 * HOUR), model: 'Gemini' },
          { ...meter('model:Claude & GPT', claudeGpt, NOW + 75 * HOUR), model: 'Claude & GPT' },
        ],
      });
    const group = (strategy: RoutingGroup['strategy']): RoutingGroup => ({ name: 'personal', strategy, members: [{ account: 'agy' }, { account: 'claude' }] });
    const used = [pools(18, 40), usage('claude', 0, 30, 72)];
    // Gemini's (90 - 18) / 26h leads Claude's (90 - 30) / 72h, and the pick names Gemini's reset.
    expect(pickFromGroup(group('pace'), accounts('gemini-4-neon-xhigh'), used, NOW)).toMatchObject({ account: 'agy', reason: 'pace', resetsAt: NOW + 26 * HOUR, model: null });
    // Unknown, the tightest pool rules: Claude & GPT's (90 - 40) / 75h trails Claude's.
    expect(pickFromGroup(group('pace'), accounts(null), used, NOW)?.account).toBe('claude');

    // The usage strategy, and whether a member has room, go by the same limits: a full Claude & GPT
    // week leaves a Gemini default room.
    const full = [pools(18, 92), usage('claude', 0, 30, 72)];
    expect(pickFromGroup(group('usage'), accounts('gemini-4-neon-xhigh'), full, NOW)?.account).toBe('agy');
    expect(pickFromGroup(group('usage'), accounts(null), full, NOW)?.account).toBe('claude');
    expect(pickFromGroup(group('fallback'), accounts('gemini-4-neon-xhigh'), full, NOW)?.account).toBe('agy');
    expect(pickFromGroup(group('fallback'), accounts(null), full, NOW)?.account).toBe('claude');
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
    const groups: RoutingGroup[] = [{ name: 'deep-luna', strategy: 'fallback', members: [{ account: 'codex', model: 'gpt-6-luna', effort: 'ultra' }] }];
    const opts = agentOptions([codex], [], null, groups);
    const chooseGroup = (effort: string | null) => startChoice([codex], [], codexEfforts, [], null, opts, 'deep-luna', { agent: 'deep-luna', effort, place: null, newWorktree: false }, () => undefined, groups, NOW);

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

