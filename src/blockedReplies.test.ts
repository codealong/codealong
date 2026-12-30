import { describe, expect, it } from 'vitest';
import { blockedEnd, blockedLabel, blockedWords, flaggedLabel } from './blockedReplies';
import { sessionFlag } from './lanes';
import * as fx from './testing/fixtures';
import type { TranscriptItem } from './types';

let at = 0;
const step = (kind: TranscriptItem['kind'], more: Partial<TranscriptItem> = {}): TranscriptItem => ({ at: 0, kind, text: kind, failed: false, cursor: ++at, n: 0, ...more });
const blocked = { by: 'Google' };
const note = () => step('note', { blocked });

describe('a reply a safety filter blocked', () => {
  it('goes by what came after it in its turn', () => {
    expect(blockedEnd([note(), step('agent')], 0, false)).toBe('went-on');
    expect(blockedEnd([note(), note(), step('tool')], 0, true)).toBe('went-on');
    expect(blockedEnd([note()], 0, true)).toBe('trying');
    expect(blockedEnd([note()], 0, false)).toBe('ended');
    for (const kind of ['you', 'codealong', 'peer'] as const) expect(blockedEnd([note(), step(kind), step('agent')], 0, true)).toBe('ended');
  });

  it('isn’t gone on from by what’s left of another blocked reply, nor by the error the turn ended on', () => {
    const partly = step('agent', { text: 'I have enough to start.', blocked });
    const error = step('agent', { text: 'API Error: it can’t help with this.', failed: true, blocked });
    expect(blockedEnd([note(), partly, error, step('you'), step('agent')], 0, false)).toBe('ended');
    expect(blockedEnd([note(), partly, step('agent')], 0, false)).toBe('went-on');
  });

  it('says whose filter it was, how often, and how it went', () => {
    expect(blockedWords(blocked, 1, 'went-on')).toBe('Google’s safety filter blocked a reply · it tried again and went on');
    expect(blockedWords(blocked, 2, 'trying')).toBe('Google’s safety filter blocked 2 replies · trying again');
    expect(blockedWords(blocked, 1, 'ended')).toBe('Google’s safety filter blocked a reply and ended the turn');
    // Its record leaves out the last of them, so it doesn’t count them here.
    expect(blockedWords(blocked, 4, 'ended')).toBe('Google’s safety filter kept blocking its replies and ended the turn');
    expect(blockedWords({ by: 'Anthropic', switchedTo: 'claude-opus-4-8' }, 2, 'went-on')).toBe('Anthropic’s safety filter blocked 2 replies · it switched to Opus 4.8 and went on');
    expect(blockedWords({}, 1, 'went-on')).toBe('The provider’s safety filter blocked a reply · it tried again and went on');
  });
});

describe('its session', () => {
  it('has a quiet chip while its agent went on, and is Flagged once a turn ended on one', () => {
    const went = fx.session({ blockedReplies: { by: 'Anthropic', times: 2, switchedTo: 'claude-opus-4-8' } });
    expect(blockedLabel(went)).toMatchObject({ label: '2 replies blocked', tone: 'quiet' });
    expect(blockedLabel(went)!.title).toContain('it switched to Opus 4.8 to go on');
    expect(flaggedLabel(went)).toBeNull();
    expect(blockedLabel(fx.session({ blockedReplies: { times: 1 } }))!.label).toBe('Reply blocked');
    expect(blockedLabel(fx.session())).toBeNull();
    expect(blockedLabel({ ...went, flagged: true })).toBeNull();
  });

  it('says once, on its Flagged chip, that its last turn ended on one', () => {
    const s = fx.session({ status: 'error', flagged: true, blocked: { at: 1, by: 'Google', said: 'Blocked.' } });
    expect(sessionFlag(s)).toBeNull();
    expect(flaggedLabel(s)).toMatchObject({ label: 'Flagged', tone: 'bad' });
    expect(flaggedLabel(s)!.title).toContain('Google’s safety filter blocked its reply and ended its last turn.');
    // One before the last, or one it's at work again after.
    for (const later of [fx.session({ flagged: true }), fx.session({ ...s, status: 'working' })]) expect(flaggedLabel(later)!.title).toContain('ended a turn of this conversation');
  });
});
