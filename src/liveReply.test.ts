import { describe, expect, it } from 'vitest';
import { latestWords, LiveReply, recordedOf, recordHas, turnOf, wordsOf, type Schedule } from './liveReply';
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

  it('keeps a message the next one takes the place of until the record has it or its turn is over', () => {
    const f = frames();
    const reply = new LiveReply(f.schedule);
    const went: string[] = [];
    reply.onLeave = (text) => {
      went.push(text);
      return '0:0';
    };
    reply.put(st('Looking at the'), true);
    f.frame();
    // Growing, it hasn't left, nor going back over what it said.
    reply.put(st('Looking at the config.\n'), true);
    f.frame();
    reply.put(st('Looking at'), true);
    f.frame();
    reply.put(st('Looking at the config.\n'), true);
    f.frame();
    expect(went).toEqual([]);
    const left = reply.getLeft();
    reply.put(st('Now the hook.'), true);
    f.frame();
    expect(went).toEqual(['Looking at the config.\n']);
    expect(reply.getLeft().map((l) => l.text)).toEqual(['Looking at the config.\n']);
    expect(reply.getLeft()).not.toBe(left);
    // A read that came back without it leaves it be.
    reply.settle('0:0', []);
    expect(reply.getLeft()).toHaveLength(1);
    reply.put(null, true);
    f.frame();
    expect(reply.getLeft().map((l) => l.text)).toEqual(['Looking at the config.\n', 'Now the hook.']);
    // The record has the first, whitespace aside.
    const kept = reply.getLeft();
    reply.settle('0:0', ['Looking at the config.']);
    expect(reply.getLeft().map((l) => l.text)).toEqual(['Now the hook.']);
    reply.settle('0:0', ['Looking at the config.']);
    expect(reply.getLeft()).not.toBe(kept);
    // Another prompt began another turn, or the turn's over.
    reply.settle('5:0', []);
    expect(reply.getLeft()).toEqual([]);
    reply.put(st('One more.'), true);
    f.frame();
    reply.put(null, true);
    f.frame();
    expect(reply.getLeft()).toHaveLength(1);
    reply.settle(null, []);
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
    reply.onLeave = () => '0:0';
    let told = 0;
    reply.subscribe(() => told++);
    reply.put(st('First.'), true);
    f.frame();
    reply.put(st('Second.'), true);
    f.frame();
    expect(told).toBe(2);
    reply.settle('1:0', []);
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
  it('is the agent’s words in the newest page of the record, wherever calls or prompts came between', () => {
    const items = [said('you', 'Go.'), said('agent', 'Old reply.'), said('codealong', 'PR news.'), said('agent', 'Looking at\n the config. '), said('tool', 'Bash · ls'), said('agent', 'Found it.'), said('result', 'ok')];
    expect(recordedOf(items)).toEqual(['Old reply.', 'Looking at the config.', 'Found it.']);
    expect(recordedOf([said('agent', 'Hi.'), said('you', 'Go.')])).toEqual(['Hi.']);
    // Only the newest page's.
    const long = [said('agent', 'Long ago.'), ...Array.from({ length: 40 }, () => said('tool', 'Bash · ls'))];
    expect(recordedOf(long)).toEqual([]);
  });

  it('has the agent’s latest words since the last prompt, whatever it did after them, and none before it says something', () => {
    // A bot's reply as it's written: what it answered stays as it goes on to its next call.
    expect(latestWords([said('you', 'ETA?'), said('agent', 'About two minutes.'), said('tool', 'Bash · npm test'), said('result', 'ok')])?.text).toBe('About two minutes.');
    expect(latestWords([said('you', 'ETA?'), said('agent', 'About two minutes.'), said('tool', 'Bash · ls'), said('agent', 'Done.'), said('tool', 'Bash · git status')])?.text).toBe('Done.');
    // What it said before what you sent last isn't its answer to it.
    expect(latestWords([said('agent', 'Running the tests.'), said('you', 'ETA?'), said('tool', 'Bash · ls')])).toBeNull();
    expect(latestWords([said('agent', 'Running the tests.'), said('codealong', 'PR news.')])).toBeNull();
    expect(latestWords([said('you', 'Go.'), said('agent', '  '), said('tool', 'Bash · ls')])).toBeNull();
  });

  it('is in the turn the last prompt began, by its place in the record', () => {
    const at = (kind: TranscriptItem['kind'], cursor: number): TranscriptItem => ({ ...said(kind, 'x'), cursor });
    expect(turnOf([at('you', 1), at('agent', 2), at('peer', 3), at('tool', 4), at('agent', 5)])).toBe('3:0');
    expect(turnOf([at('agent', 2)])).toBe('');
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
