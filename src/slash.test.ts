import { describe, expect, it } from 'vitest';
import { commandWords, COMMANDS, slashCommand, slashMatches } from './slash';
import * as fx from './testing/fixtures';
import type { Session } from './types';

const session = (harness: Session['harness'], key = `${harness}:a:1`): Session => fx.session({ key, harness });
const claude = session('claude');

describe('slashCommand', () => {
  it('takes /fork alone or with a prompt for the copy', () => {
    expect(slashCommand('/fork', claude)?.command.name).toBe('fork');
    expect(slashCommand('  /fork  ', claude)?.rest).toBe('');
    expect(slashCommand('/fork try it with a queue instead', claude)?.rest).toBe('try it with a queue instead');
    expect(slashCommand('/fork\nfirst line\nsecond line', claude)?.rest).toBe('first line\nsecond line');
  });

  it('leaves the harness’s own commands and plain text to the session', () => {
    expect(slashCommand('/compact', claude)).toBeNull();
    expect(slashCommand('/forked', claude)).toBeNull();
    expect(slashCommand('please /fork it', claude)).toBeNull();
    expect(slashCommand('/Fork', claude)).toBeNull();
  });

  it('takes /side, or /btw, with its question', () => {
    expect(slashCommand('/side why a queue?', claude)).toMatchObject({ command: { name: 'side' }, rest: 'why a queue?' });
    expect(slashCommand('/btw why a queue?', claude)).toMatchObject({ command: { name: 'side' }, rest: 'why a queue?' });
    // Alone, it shows the ones kept from before (SessionReply.tsx).
    expect(slashCommand('/side', session('codex'))?.rest).toBe('');
    expect(slashCommand('/side what is this?', session('antigravity'))).toMatchObject({ command: { name: 'side' }, rest: 'what is this?' });
    expect(slashCommand('/btw what is this?', session('antigravity'))).toMatchObject({ command: { name: 'side' }, rest: 'what is this?' });
    expect(slashCommand('/sidebar', claude)).toBeNull();
    // OpenCode has no throwaway copy. One on another machine is asked there.
    expect(slashCommand('/side why?', session('opencode'))).toBeNull();
    expect(slashCommand('/side why?', session('claude', '@ab12:claude:a:1'))?.rest).toBe('why?');
    expect(slashCommand('/fork', session('claude', '@ab12:claude:a:1'))).not.toBeNull();
  });

  it('takes /done with a prompt or alone for any non-archived, non-bot, non-orchestrator session', () => {
    expect(slashCommand('/done Go ahead and merge', claude)).toMatchObject({ command: { name: 'done' }, rest: 'Go ahead and merge' });
    expect(slashCommand('/done', claude)).toMatchObject({ command: { name: 'done' }, rest: '' });
    expect(slashCommand('/done', fx.session({ key: 'claude:a:arch', archived: true }))).toBeNull();
    expect(slashCommand('/done', fx.session({ key: 'claude:a:bot', bot: { id: 'b1', slug: 'triage', name: 'Triage', n: 1, current: true } }))).toBeNull();
  });

  it('takes /login for any session, whatever its harness, so it never reaches one', () => {
    expect(slashCommand('/login', claude)?.command.name).toBe('login');
    expect(slashCommand('/login', session('antigravity'))?.command.name).toBe('login');
    // One on another Mac's box says to sign in there (SessionReply.tsx).
    expect(slashCommand('/login', session('claude', '@ab12:claude:a:1'))?.command.name).toBe('login');
    expect(slashCommand('/logout', claude)).toBeNull();
  });

  it('is only a command where the harness can fork', () => {
    expect(slashCommand('/fork', session('codex'))).not.toBeNull();
    expect(slashCommand('/fork', session('opencode'))).not.toBeNull();
    expect(slashCommand('/fork', session('antigravity'))).toBeNull();
  });
});

describe('slashMatches', () => {
  it('offers the commands a name being typed could become', () => {
    expect(slashMatches('/', claude).map((c) => c.name)).toEqual(['fork', 'side', 'done', 'login']);
    expect(slashMatches('/s', claude).map((c) => c.name)).toEqual(['side']);
    expect(slashMatches('/d', claude).map((c) => c.name)).toEqual(['done']);
    expect(slashMatches('/done merge it', claude).map((c) => c.name)).toEqual(['done']);
    expect(slashMatches('/bt', claude).map((c) => c.name)).toEqual(['side']);
    expect(slashMatches('/btw what about', claude).map((c) => c.name)).toEqual(['side']);
    expect(slashMatches('/', session('opencode')).map((c) => c.name)).toEqual(['fork', 'done', 'login']);
    expect(slashMatches('/lo', claude).map((c) => c.name)).toEqual(['login']);
    expect(slashMatches('/fo', claude).map((c) => c.name)).toEqual(['fork']);
    expect(slashMatches('/fork and go on', claude).map((c) => c.name)).toEqual(['fork']);
    expect(slashMatches('/co', claude)).toEqual([]);
    expect(slashMatches('/fo', session('antigravity'))).toEqual([]);
    expect(slashMatches('hello', claude)).toEqual([]);
  });

  it('offers only /fork in a side conversation’s box, which takes words for the copy', () => {
    expect(slashMatches('/', claude, true).map((c) => c.name)).toEqual(['fork']);
    expect(slashMatches('/fork do all of it', claude, true).map((c) => c.name)).toEqual(['fork']);
    // /side there still asks the copy (SessionReply.tsx), but isn't offered.
    expect(slashMatches('/s', claude, true)).toEqual([]);
    expect(slashMatches('/side why?', claude, true)).toEqual([]);
  });
});

describe('commandWords', () => {
  const fork = COMMANDS.find((c) => c.name === 'fork')!;
  const side = COMMANDS.find((c) => c.name === 'side')!;

  it('says what /fork does in a side conversation’s box there', () => {
    expect(commandWords(fork, false)).toEqual({ args: '[prompt]', about: fork.about });
    expect(commandWords(fork, true)).toEqual({ args: 'what to do', about: 'a copy of the session does it in the background, told what was said here' });
    expect(commandWords(side, true)).toEqual({ args: side.args, about: side.about });
  });
});
