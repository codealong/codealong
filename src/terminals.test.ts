import { afterEach, describe, expect, it, vi } from 'vitest';

/** The app's say, held until a test gives it; its focus events, sent when a test sends one; and
 *  their listeners being in, when a test says so. */
let answer: (has: boolean) => void = () => {};
let event: (has: boolean) => void = () => {};
let listening: () => void = () => {};
let asked = 0;

vi.mock('./api', async (original) => ({
  ...(await original<typeof import('./api')>()),
  inTauri: true,
  windowKeys: vi.fn(() => {
    asked++;
    return new Promise<boolean>((resolve) => (answer = resolve));
  }),
  onWindowKeys: vi.fn((cb: (has: boolean) => void, ready?: () => void) => {
    event = cb;
    listening = ready ?? (() => {});
    return () => {};
  }),
}));

afterEach(() => {
  vi.resetModules();
  vi.unstubAllGlobals();
});

async function fresh() {
  asked = 0;
  // A window that floats says it has the keyboard while it doesn't.
  vi.stubGlobal('document', { hasFocus: () => true });
  return import('./terminals');
}

describe('whether this window has the keyboard, for a terminal’s size and colors', () => {
  it('is no until the app says, whatever the page says, asked once its events are heard', async () => {
    const t = await fresh();
    const heard: boolean[] = [];
    t.onKeysHere((has) => heard.push(has));
    expect(t.hasKeys(), 'not yet known: a kept card behind the window you’re in mustn’t give its size').toBe(false);
    expect(asked, 'not asked before a change could be heard, or one between would be lost').toBe(0);
    listening();
    expect(asked).toBe(1);
    answer(false);
    await Promise.resolve();
    expect(t.hasKeys()).toBe(false);
    event(true);
    expect(t.hasKeys()).toBe(true);
    event(false);
    expect(t.hasKeys()).toBe(false);
    expect(heard).toEqual([false, true, false]);
  });

  it('goes by the answer over an event that came before it was asked, which may have missed another', async () => {
    // Tauri hears focus before it hears blur: a blur while only focus was heard is lost.
    const t = await fresh();
    event(true);
    listening();
    answer(false);
    await Promise.resolve();
    expect(t.hasKeys()).toBe(false);
  });

  it('goes by an event that came while the app was asked, which is newer than its answer', async () => {
    const t = await fresh();
    listening();
    event(true);
    answer(false);
    await Promise.resolve();
    expect(t.hasKeys()).toBe(true);
  });
});

describe('a terminal’s text in a session’s box', () => {
  it('goes in a code block, without the blank lines at its ends, its fence longer than its backticks', async () => {
    const { boxedText } = await import('./terminals');
    expect(boxedText('\n\n  $ ls\n  a  b\n\n')).toEqual({ block: '```\n  $ ls\n  a  b\n```' });
    expect(boxedText('echo ```hi``` and ````')).toEqual({ block: '`````\necho ```hi``` and ````\n`````' });
    expect(boxedText(' \n\n')).toBeNull();
  });

  it('goes as a file past the lines a box takes', async () => {
    const { boxedText, BOX_LINES } = await import('./terminals');
    const lines = (n: number) => Array.from({ length: n }, (_, i) => `line ${i}`).join('\n');
    expect(boxedText(lines(BOX_LINES))).toHaveProperty('block');
    expect(boxedText(lines(BOX_LINES + 1))).toEqual({ file: `${lines(BOX_LINES + 1)}\n` });
  });

  it('is added to the end of what’s written to the session, a long one as an attached file', async () => {
    const { addToBox, BOX_LINES } = await import('./terminals');
    const api = await import('./api');
    const drafts = await import('./drafts');
    const saved = vi.spyOn(api, 'saveAttachment').mockResolvedValue({ kind: 'file', path: 'files/abc/terminal.txt', name: 'terminal.txt' });
    const added = vi.spyOn(drafts, 'addToDraft').mockImplementation(() => {});
    expect(await addToBox('s1', 'ok\n')).toBe(true);
    expect(added).toHaveBeenLastCalledWith('s1', '```\nok\n```');
    expect(await addToBox('s1', Array.from({ length: BOX_LINES + 5 }, () => 'x').join('\n'))).toBe(true);
    expect(saved).toHaveBeenCalledWith(expect.any(Blob), 'terminal.txt');
    expect(added).toHaveBeenLastCalledWith('s1', '[terminal.txt](files/abc/terminal.txt)');
    expect(await addToBox('s1', '\n')).toBe(false);
    expect(added).toHaveBeenCalledTimes(2);
  });

  it('is sent to the session as it would go in the box, leaving what’s written there alone', async () => {
    const { sendToTheSession } = await import('./terminals');
    const api = await import('./api');
    const drafts = await import('./drafts');
    const { session } = await import('./testing/fixtures');
    const sent = vi.spyOn(api, 'sendToSession').mockResolvedValue({ message: 'Sent.', opened: false });
    const added = vi.spyOn(drafts, 'addToDraft').mockImplementation(() => {});
    const s = session({ key: 's1' });
    expect(await sendToTheSession(s, 'Ended organization admin access.\n')).toEqual({ message: 'Sent.', opened: false });
    expect(sent).toHaveBeenLastCalledWith('s1', '```\nEnded organization admin access.\n```', false);
    expect(await sendToTheSession(s, ' \n')).toBeNull();
    expect(sent).toHaveBeenCalledTimes(1);
    expect(added).not.toHaveBeenCalled();
  });

  it('that doesn’t go is put in the session’s box, before what was written there, and the box shows it', async () => {
    const told: { key: string; text: string; focus: boolean }[] = [];
    vi.stubGlobal('window', { dispatchEvent: (e: CustomEvent) => told.push(e.detail), setInterval: () => 0, clearInterval: () => {}, setTimeout, clearTimeout });
    const { sendToTheSession } = await import('./terminals');
    const api = await import('./api');
    const drafts = await import('./drafts');
    const { session } = await import('./testing/fixtures');
    vi.spyOn(api, 'sendToSession').mockRejectedValue(new Error('It isn’t running'));
    drafts.writeDraft('s2', 'what about this');
    await expect(sendToTheSession(session({ key: 's2' }), 'npm test')).rejects.toThrow('It isn’t running. It’s in the session’s box.');
    expect(drafts.readDraft('s2')).toBe('```\nnpm test\n```\n\nwhat about this');
    // This window's box hears it too, not only another window's, which hears storage change.
    expect(told).toEqual([{ key: 's2', text: '```\nnpm test\n```\n\nwhat about this', focus: false }]);
  });

  it('goes in a block however long for a session on another Mac, as a file kept here wouldn’t go there', async () => {
    const { addToBox, sendToTheSession, boxedText, BOX_LINES } = await import('./terminals');
    const api = await import('./api');
    const drafts = await import('./drafts');
    const { session } = await import('./testing/fixtures');
    const saved = vi.spyOn(api, 'saveAttachment');
    const sent = vi.spyOn(api, 'sendToSession').mockResolvedValue({ message: 'Sent.', opened: false });
    const added = vi.spyOn(drafts, 'addToDraft').mockImplementation(() => {});
    const long = Array.from({ length: BOX_LINES + 5 }, (_, i) => `line ${i}`).join('\n');
    const block = '```\n' + long + '\n```';
    expect(boxedText(long, true)).toEqual({ block });
    const there = '@9f8e7d6c5b:claude:claude:mini-s1';
    expect(await addToBox(there, long)).toBe(true);
    expect(added).toHaveBeenLastCalledWith(there, block);
    expect(await sendToTheSession(session({ key: there }), long)).toEqual({ message: 'Sent.', opened: false });
    expect(sent).toHaveBeenLastCalledWith(there, block, false);
    expect(saved).not.toHaveBeenCalled();
  });

  it('that can’t be kept as a file is neither sent nor said to be in the box', async () => {
    const { sendToTheSession, BOX_LINES } = await import('./terminals');
    const api = await import('./api');
    const drafts = await import('./drafts');
    const { session } = await import('./testing/fixtures');
    vi.spyOn(api, 'saveAttachment').mockRejectedValue(new Error('The disk is full.'));
    const sent = vi.spyOn(api, 'sendToSession');
    const long = Array.from({ length: BOX_LINES + 1 }, () => 'x').join('\n');
    const failed = sendToTheSession(session({ key: 's3' }), long);
    await expect(failed).rejects.toThrow('Couldn’t keep the selection as a file to send: The disk is full.');
    await expect(failed).rejects.not.toThrow(/session’s box/);
    expect(sent).not.toHaveBeenCalled();
    expect(drafts.readDraft('s3')).toBe('');
  });
});

describe('a terminal that asks something', () => {
  const glance = (id: string, asks?: string, running = true) => ({ id, session: 's', title: '', shell: 'zsh', folder: '/Users/me/projects/northwind-app', startedAt: 0, running, asks });
  it('shows once as it starts asking, again for another question, and not while it goes on asking the same', async () => {
    const t = await fresh();
    const first = [glance('a', 'Continue? [y/N]'), glance('b'), glance('c', 'Name?', false)];
    expect(t.startedAsking(first, new Map()).map((g) => g.id)).toEqual(['a']);
    const before = t.askingNow(first);
    expect([...before]).toEqual([['a', 'Continue? [y/N]']]);
    expect(t.startedAsking(first, before)).toEqual([]);
    expect(t.startedAsking([glance('a', 'Password:'), glance('b', 'operator:')], before).map((g) => g.id)).toEqual(['a', 'b']);
  });
});

describe('idleRunnerOf', () => {
  const g = (id: string, extra: Record<string, unknown> = {}) => ({ id, session: 's', title: '', shell: 'zsh', folder: '/p/wt', startedAt: 0, running: true, ...extra });
  it('picks the newest idle running runner tab and skips busy, ended, host or plain shells', async () => {
    const t = await fresh();
    expect(t.idleRunnerOf([g('plain'), g('busy', { runner: true, busy: true }), g('ended', { runner: true, running: false }), g('host', { runner: true, hosts: true })])).toBeNull();
    expect(t.idleRunnerOf([g('r1', { runner: true, folder: '/p/a' }), g('r2', { runner: true, folder: '/p/b' }), g('r3', { runner: true, busy: true })])?.id).toBe('r2');
  });
});

describe('theirsRuns', () => {
  it('enables remote Run / ! only for a remote session whose Mac is online, advertises runs, and has remote control on', async () => {
    const t = await fresh();
    const key = '@a1b2c3d4e5:claude:claude:s1';
    const base = { key: 'a1b2c3d4e5', short: 'a1b2c3d4e5', name: 'Mac mini', color: 'blue', online: true, via: null, since: null, lastSeen: null, remoteControl: true, app: '0.1.0', linkedBack: true, loading: false, usage: [], kind: 'mac', runs: true };
    expect(t.theirsRuns(key, base)).toBe(true);
    expect(t.theirsRuns('claude:claude:local', base)).toBe(false);
    expect(t.theirsRuns(key, { ...base, runs: false })).toBe(false);
    expect(t.theirsRuns(key, { ...base, online: false })).toBe(false);
    expect(t.theirsRuns(key, { ...base, remoteControl: false })).toBe(false);
    expect(t.theirsRuns(key, null)).toBe(false);
  });
});
