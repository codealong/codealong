import { describe, expect, it } from 'vitest';
import { accountFor, accountsWith, BY_HAND, FIRST_RUN, freeName, JOBS, jobOf, mainCheckout, makeOp, needOf, needSays, ruleOf, whenOf } from './botJobs';
import * as fx from './testing/fixtures';
import type { Mcp } from './types';
import { newBot } from './ui/BotDialog';

const mail = JOBS.find((j) => j.id === 'inbox')!.needs![0];
const read = (account: string, ...names: string[]): Mcp => ({ account, servers: names.map((name) => ({ name, from: 'connector' })), asOf: fx.NOW });

describe('a new bot’s times', () => {
  // Each is held to be one a schedule takes by the engine's bots/make.rs `the_times_new_bot_writes_are_read`.
  it('are written as a schedule’s are', () => {
    const at = (often: typeof BY_HAND.often, over = {}) => ruleOf({ ...BY_HAND, often, ...over });
    expect(at('weekdays')).toBe('weekdays 9:00');
    expect(at('daily', { at: '18:30' })).toBe('daily 18:30');
    expect(at('weekly', { day: 'fri', at: '16:00' })).toBe('fri 16:00');
    expect(at('monthly')).toBe('monthly 1 9:00');
    expect(at('hourly')).toBe('every 1h');
    expect(at('other', { rule: ' mon,thu 10:30 ' })).toBe('mon,thu 10:30');
  });

  it('read back as they were picked, and any other as it’s written', () => {
    for (const rule of ['weekdays 9:00', 'daily 18:30', 'fri 16:00', 'monthly 1 9:00', 'every 1h']) {
      const when = whenOf(rule);
      expect(when.often, rule).not.toBe('other');
      expect(ruleOf(when)).toBe(rule);
    }
    expect(whenOf('Weekdays 09:00')).toEqual(whenOf('weekdays 9:00'));
    for (const rule of ['mon,thu 10:30', 'every 2h', 'cron 0 9 * * 1-5', 'daily 6pm', 'monthly last 17:00']) expect(whenOf(rule)).toMatchObject({ often: 'other', rule });
  });

  it('are none for a bot only you wake', () => {
    expect(ruleOf(BY_HAND)).toBeNull();
  });
});

describe('making one', () => {
  const bot = { ...newBot(''), name: 'Morning brief', prompt: 'Tell me what changed.' };

  it('makes the schedule that wakes it and sends its first run with it', () => {
    const op = makeOp(bot, { ...BY_HAND, often: 'weekdays' }, true);
    expect(op).toMatchObject({ op: 'make', bot: { name: 'Morning brief' }, wakes: [{ name: 'Morning brief', rule: 'weekdays 9:00' }], first: FIRST_RUN });
    // What a schedule starts says nothing to you unless it's told to, which you wouldn't know to ask.
    expect(op.op === 'make' && op.wakes[0].prompt).toContain('`say` tool');
  });

  it('wakes it with nothing, and sends it nothing, where you chose that', () => {
    expect(makeOp(bot, BY_HAND, false)).toMatchObject({ wakes: [], first: '' });
  });

  it('never has it ask before it changes anything, or do more than its account may', () => {
    expect(makeOp(bot, BY_HAND, false)).toMatchObject({ bot: { may: { wake: false } } });
    expect('asksFirst' in bot).toBe(false);
  });
});

describe('the jobs to start from', () => {
  it('are known by their words until you change them', () => {
    for (const j of JOBS.filter((x) => !x.watches)) expect(jobOf(`${j.prompt}\n`)).toBe(j);
    expect(jobOf('Give me a brief')).toBeUndefined();
    expect(jobOf('')).toBeUndefined();
  });

  it('say what they do without a word of Codealong’s own', () => {
    for (const j of JOBS) expect(j.prompt).not.toMatch(/standing prompt|worktree|harness|codealong [a-z]+ /);
  });

  it('are named so that a second one can be made', () => {
    const bots = [fx.bot({ name: 'Morning brief' }), fx.bot({ name: 'morning brief 2' })];
    expect(freeName('Morning brief', bots)).toBe('Morning brief 3');
    expect(freeName('Weekly report', bots)).toBe('Weekly report');
  });
});

describe('what a job needs', () => {
  const accounts = [{ name: 'atlas' }, { name: 'kestrel' }];

  it('is found on the accounts with a connector for it, whatever it’s called', () => {
    const mcp = [read('atlas', 'Figma', 'Google Calendar'), read('kestrel', 'Microsoft 365'), read('gone', 'Gmail')];
    expect(accountsWith(mail, mcp, accounts)).toEqual([{ account: 'kestrel', server: 'Microsoft 365' }]);
    expect(accountsWith(needOf('google-calendar'), mcp, accounts)).toEqual([{ account: 'atlas', server: 'Google Calendar' }]);
    expect(needOf('Email')).toBe(mail);
  });

  it('puts it on the account with the most of it, else on none', () => {
    const mcp = [read('atlas', 'Gmail'), read('kestrel', 'Gmail', 'Slack')];
    expect(accountFor([mail], mcp, accounts, null)).toBe('atlas');
    expect(accountFor([mail, needOf('Slack')], mcp, accounts, null)).toBe('kestrel');
    expect(accountFor([needOf('Linear')], mcp, accounts, null)).toBe('');
    expect(accountFor([], mcp, accounts, null)).toBe('');
  });

  it('is said for the account the bot starts on', () => {
    const mcp = [read('atlas', 'Figma'), read('kestrel', 'claude.ai Gmail')];
    expect(needSays(mail, mcp, accounts, 'kestrel', null)).toEqual({ ok: true, text: 'claude.ai Gmail, on kestrel' });
    expect(needSays(mail, mcp, accounts, 'atlas', null)).toMatchObject({ ok: false, text: expect.stringContaining('Your mail is connected on kestrel') });
    expect(needSays(needOf('Slack'), mcp, accounts, '', null)).toMatchObject({ ok: false, text: expect.stringContaining('Slack isn’t connected to any of your accounts yet') });
  });

  it('stays inside the boundary Auto keeps to, and says which account outside has it', () => {
    const three = [...accounts, { name: 'orbit' }];
    const mcp = [read('atlas', 'Gmail'), read('kestrel', 'Gmail', 'Slack'), read('orbit', 'Figma')];
    const slack = needOf('Slack');
    const keeps = { boundary: 'northwind', inside: ['atlas', 'orbit'] };
    expect(accountFor([slack], mcp, three, keeps), 'left on Auto').toBe('');
    expect(accountFor([mail, slack], mcp, three, keeps), 'on what has some of it inside').toBe('atlas');
    const outside = { ok: false, text: 'Slack is connected on kestrel, outside the boundary Auto keeps to (northwind). To run the bot there, pick it in the box above.' };
    expect(needSays(slack, mcp, three, '', keeps)).toEqual(outside);
    expect(needSays(slack, mcp, three, 'atlas', keeps)).toEqual(outside);
    expect(needSays(slack, mcp, three, 'kestrel', keeps), 'once you’ve put it there').toEqual({ ok: true, text: 'Slack, on kestrel' });
    // One inside has it, so none outside is offered.
    expect(needSays(mail, mcp, three, '', keeps)?.text).toBe('Your mail is connected on atlas: pick it in the box above.');
  });

  it('isn’t said to be missing before anything was read', () => {
    expect(needSays(mail, undefined, accounts, '', null)).toBeNull();
    expect(needSays(mail, [{ ...read('atlas'), asOf: null }], accounts, '', null)).toBeNull();
  });
});

describe('where a bot for a project works', () => {
  it('is its main checkout here, the one worked in latest', () => {
    const at = (path: string, over = {}) => fx.lane({ id: path, path, project: 'Atlas', origin: 'main', ...over });
    const lanes = [at('/a', { lastActivity: 1 }), at('/b', { lastActivity: 2 }), at('/c', { lastActivity: 3, origin: 'script' }), at('/d', { lastActivity: 4, project: 'Kestrel' })];
    expect(mainCheckout('Atlas', lanes)).toBe('/b');
    expect(mainCheckout('Northwind', lanes)).toBe('');
    expect(mainCheckout('', lanes)).toBe('');
  });
});
