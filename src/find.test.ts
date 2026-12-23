import { describe, expect, it } from 'vitest';
import { findIn, findWords, type FindableLine } from './find';

interface Line extends FindableLine<Line> {
  id: string;
}

const line = (id: string, text: string, more: Partial<Line> = {}): Line => ({ id, text, ...more });

/** An agent menu as it's listed: Auto, two harnesses' accounts under their own names, and one
 *  whose models come in levels. */
const MENU: { key: string; options: Line[] }[] = [
  { key: 'auto', options: [line('auto', 'auto', { also: 'codex Codex gpt-6.3-astra GPT-6.3-Astra' }), line('reviewers', 'reviewers', { also: 'claude Claude Code opus Opus 5.6' })] },
  {
    key: 'claude',
    options: [line('opus1m', 'claude Claude Code Opus 5.6 1M opus[1m] default'), line('fable', 'claude Claude Code Fable 5.2 fable'), line('opus', 'claude Claude Code Opus 5.6 opus'), line('sonnet', 'claude Claude Code Sonnet sonnet', { unversioned: true }), line('sonnet1m', 'claude Claude Code Sonnet 1M sonnet[1m]', { unversioned: true }), line('opusplan', 'claude Claude Code Opus Plan Mode opusplan')],
  },
  { key: 'codex', options: [line('astra63', 'codex Codex GPT-6.3-Astra gpt-6.3-astra default'), line('astra62', 'codex Codex GPT-6.2-Astra gpt-6.2-astra'), line('astra6', 'codex Codex GPT-6-Astra gpt-6-astra'), line('luna56', 'codex Codex GPT-5.6-Luna gpt-5.6-luna')] },
  {
    key: 'google',
    options: [
      line('neon', 'google Antigravity Gemini Neon', { finer: [line('neon-low', 'google Antigravity Gemini Neon Low gemini-4-neon-low'), line('neon-high', 'google Antigravity Gemini Neon High gemini-4-neon-high')] }),
      line('opus55', 'google Antigravity Claude Opus 5.5 (High) claude-opus-5-5-high'),
      line('off', 'google Antigravity Neon Next', { disabled: true }),
    ],
  },
];

const found = (typed: string) => findIn(MENU, typed).flatMap((s) => s.options.map((o) => o.id));

describe('finding a model in an agent menu', () => {
  it('reads versions out of names and ids', () => {
    expect(findWords('claude-opus-5-6[1m]')).toEqual(['claude', 'opus', '5.6', '1m']);
    expect(findWords('GPT6.3 Astra')).toEqual(['gpt', '6.3', 'astra']);
    expect(findWords(' · ')).toEqual([]);
  });

  it('finds a version whatever the name around it', () => {
    expect(found('claude 5.6')).toEqual(['opus1m', 'opus', 'reviewers']);
    expect(found('5.6 claude')).toEqual(found('claude 5.6'));
    expect(found('claude 5.5')).toEqual(['opus55']);
    expect(found('opus-5-6')[0]).toBe('opus1m');
    expect(found('gpt6.3')).toEqual(['astra63', 'auto']);
    expect(found('gpt 56')).toEqual(['luna56']);
  });

  it('puts a line’s own name before what Auto would start, and the closest version first', () => {
    expect(found('astra')).toEqual(['astra63', 'astra62', 'astra6', 'auto']);
    expect(found('gpt 6')[0]).toBe('astra6');
    expect(found('auto')).toEqual(['auto']);
  });

  it('finds the start and the middle of a word, and words run together', () => {
    expect(found('son 1m')).toEqual(['sonnet1m']);
    expect(found('claudecode fable')).toEqual(['fable']);
    expect(found('una')).toEqual(['luna56']);
  });

  it('brings a level out of the line that stands for it only when it’s typed', () => {
    expect(found('neon')).toEqual(['neon', 'off']);
    expect(found('neon low')).toEqual(['neon-low']);
    expect(found('gemini 4')).toEqual(['neon-low', 'neon-high']);
  });

  it('looks loosely only when nothing has the words as typed', () => {
    expect(found('snnt')).toEqual(['sonnet', 'sonnet1m']);
    expect(found('cluade fabel')).toEqual(['fable']);
    expect(found('antigravty neon')).toEqual(['neon', 'off']);
    // Sonnet's version isn't known, so it may be the one meant; Opus's is, and it isn't, nor is
    // Opus Plan Mode, which is no version of it.
    expect(found('sonnet 5.6')).toEqual(['sonnet', 'sonnet1m']);
    expect(found('opus 5.7')).toEqual([]);
    expect(found('9.9')).toEqual([]);
    expect(found('zzqx')).toEqual([]);
  });

  it('lists everything as it was with nothing typed', () => {
    expect(findIn(MENU, '  ')).toBe(MENU);
  });
});
