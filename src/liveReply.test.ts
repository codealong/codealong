import { describe, expect, it } from 'vitest';
import { LiveReply, recordedOf, recordHas, wordsOf, type Schedule } from './liveReply';
import type { TranscriptItem } from './types';

/** A frame that comes when the test says. */
function frames() {
  let due: (() => void)[] = [];
  const schedule: Schedule = (run) => {
    due.push(run);
    return () => {
      due = due.filter((r) => r !== run);
    };
  };
  const frame = () => {
    const now = due;
    due = [];
    for (const run of now) run();
  };
  return { schedule, frame, waiting: () => due.length };
}

const st = (text: string) => ({ key: 'k', text, tool: null });

describe('LiveReply', () => {
  it('shows only the latest of the chunks that came within a frame, once', () => {
    const f = frames();
    const reply = new LiveReply(f.schedule);
    const shown: (string | undefined)[] = [];
    reply.subscribe(() => shown.push(reply.get()?.text));
    reply.put(st('a'), true);
    reply.put(st('ab'), true);
    reply.put(st('abc'), true);
    expect(f.waiting()).toBe(1);
    expect(reply.get()).toBeNull();
    f.frame();
    expect(shown).toEqual(['abc']);
    // The last one is never dropped: it shows at the next frame.
    reply.put(st('abcd'), true);
    f.frame();
    expect(shown).toEqual(['abc', 'abcd']);
  });

  it('asks whether to follow as it shows, when any chunk that frame came as it was written', () => {
    const f = frames();
    const reply = new LiveReply(f.schedule);
    let asked = 0;
    reply.onFollow = () => asked++;
    reply.put(st('a'), true);
    reply.put(st('ab'), false);
    expect(asked).toBe(0);
    f.frame();
    expect(asked).toBe(1);
    // One asked for only doesn't.
    reply.put(st('abc'), false);
    f.frame();
    expect(asked).toBe(1);
    // A tool starting or stopping without reply text changing doesn't change the conversation's
    // length, so it doesn't ask to follow either.
    reply.put({ key: 'k', text: 'abc', tool: 'Terminal' }, true);
    f.frame();
    expect(reply.get()?.tool).toBe('Terminal');
    expect(asked).toBe(1);
    reply.put({ key: 'k', text: 'abc', tool: null }, true);
    f.frame();
    expect(reply.get()?.tool).toBeNull();
    expect(asked).toBe(1);
  });

  it('clears at once, dropping what was waiting', () => {
    const f = frames();
    const reply = new LiveReply(f.schedule);
    reply.put(st('a'), true);
    f.frame();
    reply.put(st('ab'), true);
    reply.clear();
    expect(reply.get()).toBeNull();
    expect(f.waiting()).toBe(0);
    f.frame();
    expect(reply.get()).toBeNull();
  });

  it('keeps a message the next one takes the place of until a read asked after it went lands', () => {
    const f = frames();
    const reply = new LiveReply(f.schedule);
    let asked = 3;
    const went: string[] = [];
    reply.onLeave = (text) => {
      went.push(text);
      return asked;
    };
    reply.put(st('Looking at the'), true);
    f.frame();
    // Growing, it hasn't left.
    reply.put(st('Looking at the config.\n'), true);
    f.frame();
    expect(went).toEqual([]);
    const left = reply.getLeft();
    reply.put(st('Now the hook.'), true);
    f.frame();
    expect(went).toEqual(['Looking at the config.\n']);
    expect(reply.getLeft().map((l) => l.text)).toEqual(['Looking at the config.\n']);
    expect(reply.getLeft()).not.toBe(left);
    // A read that was on its way as it left doesn't take it; the one after does.
    reply.landed(3);
    expect(reply.getLeft()).toHaveLength(1);
    asked = 4;
    reply.put(null, true);
    f.frame();
    expect(reply.getLeft().map((l) => l.text)).toEqual(['Looking at the config.\n', 'Now the hook.']);
    reply.landed(4);
    expect(reply.getLeft().map((l) => l.text)).toEqual(['Now the hook.']);
    reply.landed(5);
    expect(reply.getLeft()).toEqual([]);
  });

  it('keeps nothing the thread has from its record, nor without a thread to ask', () => {
    const f = frames();
    const reply = new LiveReply(f.schedule);
    reply.put(st('Done.'), true);
    f.frame();
    reply.put(null, true);
    f.frame();
    expect(reply.getLeft()).toEqual([]);
    reply.onLeave = () => null;
    reply.put(st('Done again.'), true);
    f.frame();
    reply.put(null, false);
    f.frame();
    expect(reply.getLeft()).toEqual([]);
  });

  it('tells those listening when what it keeps changes, and lets it all go as another session opens', () => {
    const f = frames();
    const reply = new LiveReply(f.schedule);
    reply.onLeave = () => 0;
    let told = 0;
    reply.subscribe(() => told++);
    reply.put(st('First.'), true);
    f.frame();
    reply.put(st('Second.'), true);
    f.frame();
    expect(told).toBe(2);
    reply.landed(1);
    expect(told).toBe(3);
    reply.put(st('Third.'), true);
    f.frame();
    reply.clear();
    expect(reply.getLeft()).toEqual([]);
    expect(reply.get()).toBeNull();
  });
});

const said = (kind: TranscriptItem['kind'], text: string): TranscriptItem => ({ at: 0, kind, text, failed: false, cursor: 0, n: 0 });

describe('what the record has of the turn', () => {
  it('is the agent’s words since the last prompt, of anyone’s, wherever calls came between', () => {
    const items = [said('you', 'Go.'), said('agent', 'Old reply.'), said('codealong', 'PR news.'), said('agent', 'Looking at\n the config. '), said('tool', 'Bash · ls'), said('agent', 'Found it.'), said('result', 'ok')];
    expect(recordedOf(items)).toEqual(['Found it.', 'Looking at the config.']);
    expect(recordedOf([said('agent', 'Hi.'), said('you', 'Go.')])).toEqual([]);
  });

  it('has a live reply its words begin with, whitespace aside', () => {
    const recorded = recordedOf([said('you', 'Go.'), said('agent', 'Looking at the config.\n\nIt reads fine.')]);
    expect(recordHas('Looking at the config.\n', recorded)).toBe(true);
    expect(recordHas('Looking at  the', recorded)).toBe(true);
    expect(recordHas('Looking elsewhere.', recorded)).toBe(false);
    expect(recordHas('  ', recorded)).toBe(false);
    expect(wordsOf(' a\n b\t c ')).toBe('a b c');
  });
});
