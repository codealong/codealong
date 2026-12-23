import { describe, expect, it } from 'vitest';
import { awayActs, awayHint, awayKept, awayLine, awayMeans, awayOf, awaySends, earlierWords, type Away } from './away';
import * as fx from './testing/fixtures';

const MIN = 60_000;
const mini = (over: Parameters<typeof fx.deviceView>[0] = {}) => fx.deviceView({ name: 'Mac mini', lastSeen: fx.NOW - 2 * MIN, ...over });
const away = (over: Parameters<typeof fx.deviceView>[0] = {}): Away => awayOf(mini(over))!;

describe('why nothing reaches a device', () => {
  it('is nothing while it’s connected and has this one linked, and for this one’s own', () => {
    expect(awayOf(mini({ online: true }))).toBeNull();
    expect(awayOf(null)).toBeNull();
    expect(awayOf(undefined)).toBeNull();
  });

  it('is that it’s away, that this machine is cut off, or that it forgot this one, which it does while connected', () => {
    expect(away().why).toBe('away');
    expect(away({ cutOff: 'tailnet' }).why).toBe('tailnet');
    expect(away({ cutOff: 'internet' }).why).toBe('internet');
    expect(away({ online: true, linkedBack: false }).why).toBe('unlinked');
    // Away, whether it still has this one linked is an old answer.
    expect(away({ linkedBack: false }).why).toBe('away');
  });
});

describe('what a panel says of it', () => {
  it('says when it went, for as long as it’s away, or only that it is', () => {
    expect(awayLine(away(), fx.NOW)).toBe('Mac mini went away 2m ago');
    expect(awayLine(away(), fx.NOW + 58 * MIN)).toBe('Mac mini went away 1h ago');
    expect(awayLine(away({ lastSeen: null }), fx.NOW)).toBe('Mac mini is away');
    expect(awayLine(away({ cutOff: 'tailnet' }), fx.NOW)).toBe('This Mac isn’t on your tailnet');
    expect(awayLine(away({ cutOff: 'internet' }), fx.NOW)).toBe('This Mac isn’t online');
    expect(awayLine(away({ online: true, linkedBack: false }), fx.NOW)).toBe('Mac mini doesn’t have this Mac linked any more');
  });

  it('says what that means for what shows, and nothing where the line says it all', () => {
    const says = (a: Away, ...rest: [Parameters<typeof awayMeans>[1], boolean]) => awayMeans(a, ...rest)?.text;
    expect(says(away(), 'nothing', false)).toBe('The conversation shows as soon as it’s back.');
    expect(says(away(), 'words', true)).toBe('The rest of the conversation shows as soon as it’s back.');
    expect(says(away(), 'page', true)).toBe('The session was working then, and may still be.');
    expect(awayMeans(away(), 'page', false)).toBeNull();
    // What's put right here has the way to where, whatever shows.
    for (const shown of ['nothing', 'words', 'page'] as const) {
      expect(awayMeans(away({ cutOff: 'tailnet' }), shown, true)).toEqual({ text: 'Mac mini can’t be reached until it is.', devices: true });
      expect(awayMeans(away({ online: true, linkedBack: false }), shown, true)).toEqual({ text: 'Unlink it here, then link again.', devices: true });
    }
  });

  it('says of the box when what’s in it can go', () => {
    const [gone, off, forgot] = [away(), away({ cutOff: 'internet' }), away({ online: true, linkedBack: false })];
    expect([gone, off, forgot].map((a) => awayHint(a, false))).toEqual(['Write now, send once it’s back', 'Write now, send once it’s connected', 'Write now, send once it’s linked again']);
    expect(awayHint(gone, true)).toBe('Write your answer now, send it once it’s back');
    expect([gone, off, forgot].map(awayKept)).toEqual(['Kept as a draft until it’s back', 'Kept as a draft until it’s connected', 'Kept as a draft until it’s linked again']);
    expect([gone, off, forgot].map(awaySends)).toEqual(['Send works once Mac mini is back', 'Send works once Mac mini is connected', 'Send works once Mac mini is linked again']);
  });

  it('says why a button on the strip waits', () => {
    expect(awayActs(away())).toBe('Mac mini is away, and it keeps its own sessions: this works once it’s back');
    expect(awayActs(away({ cutOff: 'tailnet' }))).toMatch(/^Mac mini can’t be reached/);
    expect(awayActs(away({ online: true, linkedBack: false }))).toMatch(/^Mac mini doesn’t have this Mac linked/);
  });

  it('says where the earlier messages are, which it reads itself while it can', () => {
    expect(earlierWords(away())).toBe('Earlier messages are on Mac mini');
    expect(earlierWords(null)).toBe('Loading earlier…');
  });
});
