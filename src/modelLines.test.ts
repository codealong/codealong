import { describe, expect, it } from 'vitest';
import { accountLines, levelsOf, levelStep, modelLines } from './modelLines';
import * as fx from './testing/fixtures';
import type { StartAccount } from './types';

const PLACES: StartAccount['places'] = [{ place: 'terminal', label: 'Ghostty' }];
const GEMINI = [
  { id: 'gemini-4-neon-high', label: 'Gemini Neon (High)' },
  { id: 'gemini-4-neon-xhigh', label: 'Gemini Neon (XHigh)' },
  { id: 'gemini-4-neon-low', label: 'Gemini Neon (Low)' },
  { id: 'gemini-pro-orchestrator-neon', label: 'Orchestrator (Neon)' },
  { id: 'claude-opus-5-5-low', label: 'Claude Opus 5.5 (Low)' },
  { id: 'claude-opus-5-5-high', label: 'Claude Opus 5.5 (High)' },
  { id: 'gemini-flash-high', label: 'Gemini Flash (High)' },
];
const claude = fx.startAccount({
  name: 'work',
  places: PLACES,
  defaultModel: 'opus[1m]',
  models: [{ id: 'fable', label: 'Fable 5.2' }, { id: 'opus', label: 'Opus 5.6' }, { id: 'opus[1m]', label: 'Opus 5.6 (1M context)' }, { id: 'opusplan', label: 'Opus Plan Mode: Opus to plan, Sonnet to build' }],
});
const google = fx.startAccount({ name: 'google', harness: 'antigravity', places: PLACES, defaultModel: 'gemini-4-neon-xhigh', models: GEMINI });
const said = (a: StartAccount, ...rest: [chosen?: string | null, own?: 'named' | 'auto' | 'none', comesTo?: string | null]) => accountLines(a, [], ...rest).map((l) => [l.label, l.detail, l.model]);

describe('an account’s models as an agent menu lists them', () => {
  it('lists the ones that differ only in their level once, the rest as they are', () => {
    expect(modelLines(GEMINI).map((l) => [l.name, l.levels.map((x) => x.id)])).toEqual([
      ['Gemini Neon', ['low', 'high', 'xhigh']],
      ['Orchestrator (Neon)', []],
      ['Claude Opus 5.5', ['low', 'high']],
      ['Gemini Flash (High)', []],
    ]);
    // A name that ends in a word for a level isn't one at it unless its label says so too.
    expect(modelLines([{ id: 'gpt-5-codex', label: 'GPT-5 Codex' }, { id: 'gpt-5-codex-max', label: 'GPT-5 Codex Max' }])).toHaveLength(2);
  });

  it('says which is the default on its own line, first, rather than on one more', () => {
    expect(said(claude)).toEqual([
      ['Opus 5.6 1M', 'Default', null],
      ['Fable 5.2', null, 'fable'],
      ['Opus 5.6', null, 'opus'],
      ['Opus Plan Mode', 'Opus to plan, Sonnet to build', 'opusplan'],
    ]);
    // Asked for by its name, that line is still it.
    expect(said(claude, 'opus[1m]')[0]).toEqual(['Opus 5.6 1M', 'Default', 'opus[1m]']);
  });

  it('has a line for a default it doesn’t list, or doesn’t know', () => {
    expect(said({ ...claude, defaultModel: 'claude-opus-4-8' })[0]).toEqual(['Opus 4.8', 'Default', null]);
    expect(said({ ...claude, defaultModel: null })[0]).toEqual(['Default', 'The one Claude Code starts on', null]);
    expect(said({ ...claude, defaultModel: 'claude-opus-4-8' })).toHaveLength(5);
  });

  it('asks for the default by its name where asking for none keeps a session on its own model', () => {
    expect(said(claude, null, 'named', 'fable')).toEqual([
      ['Fable 5.2', 'Its model', null],
      ['Opus 5.6 1M', 'Default', 'opus[1m]'],
      ['Opus 5.6', null, 'opus'],
      ['Opus Plan Mode', 'Opus to plan, Sonnet to build', 'opusplan'],
    ]);
    // One it doesn't list has a line of its own, to go back to.
    expect(said(claude, 'fable', 'named', 'claude-opus-4-8').slice(0, 3)).toEqual([['Opus 4.8', 'Its model', null], ['Opus 5.6 1M', 'Default', 'opus[1m]'], ['Fable 5.2', null, 'fable']]);
    // At another level than the default's, it's still its own; the default is a step away.
    expect(said(google, null, 'named', 'gemini-4-neon-low')[0]).toEqual(['Gemini Neon', 'Its model', null]);
    expect(said(google, null, 'named', 'claude-opus-5-5-low').slice(0, 2)).toEqual([['Claude Opus 5.5', 'Its model', null], ['Gemini Neon', 'Default', 'gemini-4-neon-xhigh']]);
  });

  it('knows which lines don’t say their version', () => {
    const unsaid = (a: StartAccount) => accountLines(a, [], undefined).filter((l) => l.unversioned).map((l) => l.label);
    expect(unsaid({ ...claude, models: [...claude.models!, { id: 'sonnet[1m]', label: 'Sonnet (1M context)' }] })).toEqual(['Sonnet 1M']);
    expect(unsaid(google)).toEqual(['Orchestrator (Neon)', 'Gemini Flash (High)']);
  });

  it('keeps Auto a line of its own, and leaves the account’s own out where only a name can be asked for', () => {
    expect(said(claude, undefined, 'auto').map((l) => l[2])).toEqual([null, 'fable', 'opus', 'opus[1m]', 'opusplan']);
    expect(said(claude, undefined, 'none').map((l) => l[2])).toEqual(['fable', 'opus', 'opus[1m]', 'opusplan']);
  });

  it('goes to the level nearest the one it’s at, and stays on the model that’s chosen', () => {
    expect(said(google)).toEqual([
      ['Gemini Neon', 'Default', null],
      ['Orchestrator (Neon)', null, 'gemini-pro-orchestrator-neon'],
      ['Claude Opus 5.5', null, 'claude-opus-5-5-high'],
      ['Gemini Flash (High)', null, 'gemini-flash-high'],
    ]);
    expect(said(google, 'gemini-4-neon-low').map((l) => l[2])).toEqual(['gemini-4-neon-low', 'gemini-pro-orchestrator-neon', 'claude-opus-5-5-low', 'gemini-flash-high']);
  });

  it('has the levels a model comes in, and steps between them', () => {
    const levels = levelsOf(GEMINI, 'gemini-4-neon-high');
    expect(levels.map((l) => l.label)).toEqual(['Low', 'High', 'XHigh']);
    expect(levelsOf(GEMINI, 'gemini-flash-high')).toEqual([]);
    expect(levelsOf(GEMINI, null)).toEqual([]);
    expect([levelStep(levels, 'gemini-4-neon-high', 1), levelStep(levels, 'gemini-4-neon-xhigh', 1), levelStep(levels, 'gemini-4-neon-high', -1), levelStep(levels, 'elsewhere', 1)]).toEqual(['gemini-4-neon-xhigh', 'gemini-4-neon-xhigh', 'gemini-4-neon-low', null]);
  });
});
