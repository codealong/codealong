// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import type { ReactNode } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { act, engine, settle } from '../testing/dom';
import { botAddress } from '../botConversation';
import * as fx from '../testing/fixtures';
import { BOT_SAID, type BotEntry, type BotItem, type FileAt, type TranscriptItem } from '../types';
import { BotAskOver } from './BotAsk';
import { BotConversation } from './BotConversation';
import { SessionFilesHost } from './filePreview/SessionFiles';

// The pictures and files a bot on another machine names in what it says to you: what it said is in
// its own conversation, in no session's record, so they're asked for by the bot and when it said it.
// Its asks and posts only named their pictures as on the session's machine (2026-12-24).

globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

const MINI = '@9f8e7d6c5b:';
const KEY = `${MINI}claude:claude:kestrel-7`;
const BOT = `${MINI}bot:b-kes`;
const LOOKS = '/Users/me/projects/kestrel/out/looks.png';
const PNG = '0123456789abcdef.png';
const s = fx.session({ key: KEY, status: 'idle', bot: { id: `${MINI}b-kes`, slug: 'kestrel', name: 'Kestrel', n: 7, current: true, paused: false } });
const bot = (more: Partial<BotItem> = {}) => ({ id: `${MINI}b-kes`, slug: 'kestrel', name: 'Kestrel', n: 7, session: KEY, past: [], runs: [], triggers: [], ...more }) as unknown as BotItem;
const question = { question: 'Which look goes in?', header: null, options: [{ label: 'The new one', description: null }], multiSelect: false, form: null };

let root: Root | null = null;
afterEach(() => {
  act(() => root?.unmount());
  root = null;
});

async function show(node: ReactNode): Promise<HTMLElement> {
  const el = document.body.appendChild(document.createElement('div'));
  root = createRoot(el);
  act(() => root!.render(node));
  await settle();
  await settle();
  return el;
}
const said = async (entries: BotEntry[], session = s) => {
  engine.answer('bot_conversation', { start: 0, entries });
  return show(<BotConversation bot={bot({ said: 9_000 })} session={session} now={9_500} onShowSession={() => {}} />);
};
const pictures = (el: Element) => [...el.querySelectorAll('.ca-md-img img')].map((i) => i.getAttribute('src'));

describe('what a bot on another machine shows you', () => {
  it('names a bot by its machine and its id, wherever it is', () => {
    expect([botAddress(`${MINI}b-kes`), botAddress('b-kes')]).toEqual([BOT, 'bot:b-kes']);
  });

  it('has its ask’s pictures come from its machine, asked for by the bot and when it asked', async () => {
    engine.answer('session_picture', () => PNG);
    const ask = { id: 'ask-1', at: 5_000, title: 'Kestrel’s looks', text: `Two looks:\n\n![Both looks](${LOOKS})`, session: KEY, questions: [{ ...question, question: `Which?\n\n![Up close](${LOOKS})` }] };
    const el = await show(<BotAskOver bot={bot({ asks: [ask] })} session={s} now={6_000} />);
    const asked = { key: BOT, cursor: 5_000, n: BOT_SAID, path: LOOKS };
    expect(engine.sent('session_picture')).toEqual([asked, asked]);
    expect(pictures(el)).toHaveLength(2);
    expect(pictures(el)[0]).toContain(PNG);
    expect(el.querySelector('.ca-botask-context .ca-md-img-cap')?.textContent).toBe('Both looks');
    expect(el.textContent).not.toContain('on the session’s machine');
  });

  it('has the pictures in its conversation come too, each by when that was said', async () => {
    engine.answer('session_picture', (args: Record<string, unknown>) => {
      if (args.cursor === 3_000) throw new Error('looks.png is gone from the machine it was on.');
      return PNG;
    });
    const el = await said([
      { kind: 'post', at: 1_000, session: KEY, n: 7, text: `![First](${LOOKS})` },
      { kind: 'ask', id: 'ask-1', at: 2_000, session: KEY, n: 7, title: 'Looks', text: `![Second](${LOOKS})`, questions: [question] },
      { kind: 'post', at: 3_000, session: KEY, n: 7, text: `![Third](${LOOKS})` },
    ]);
    expect(engine.sent('session_picture').map((a) => [a.key, a.cursor, a.n])).toEqual([1_000, 2_000, 3_000].map((at) => [BOT, at, BOT_SAID]));
    expect(pictures(el)).toHaveLength(2);
    expect(el.textContent).toContain('Third · looks.png is gone from the machine it was on.');
  });

  it('doesn’t ask for what it said on a machine it has moved from', async () => {
    const el = await said([{ kind: 'post', at: 1_000, session: '@1a2b3c4d5e:claude:claude:kestrel-3', n: 3, text: `![First](${LOOKS})` }]);
    expect(engine.sent('session_picture')).toEqual([]);
    expect(el.textContent).toContain('First · on the session’s machine');
  });

  it('shows the pictures in its reply as it’s written, from its session’s record', async () => {
    engine.answer('session_picture', () => PNG);
    const items: TranscriptItem[] = [
      { at: 7_000, kind: 'you', text: 'Show me', failed: false, cursor: 400, n: 0 },
      { at: 8_000, kind: 'agent', text: `So far: ![So far](${LOOKS})`, failed: false, cursor: 512, n: 1 },
    ];
    engine.answer('session_page', { items, before: null, after: 900 });
    engine.answer('session_stream', null);
    const el = await said([{ kind: 'you', at: 7_000, session: KEY, n: 7, text: 'Show me' }], { ...s, status: 'working', lastPromptAt: 7_000 });
    expect(engine.sent('session_picture')).toEqual([{ key: KEY, cursor: 512, n: 1, path: LOOKS }]);
    expect(pictures(el)).toHaveLength(1);
  });

  it('makes a file it names open from its machine, found the same way', async () => {
    const PLAN = '/Users/me/projects/kestrel/plan.md';
    engine.answer('session_files', { bundles: [] });
    engine.answer('session_file_stat', (args: Record<string, unknown>) => (args.files as FileAt[]).map((at) => (at.path === PLAN ? { path: PLAN, shown: PLAN, name: 'plan.md', kind: 'file', size: 9, changed: 1 } : null)));
    const ask = { id: 'ask-2', at: 5_000, title: 'Kestrel’s plan', text: `It’s in [the plan](${PLAN}).`, session: KEY, questions: [question] };
    const el = await show(
      <SessionFilesHost sessionKey={KEY} device={{ name: 'Mini', short: '9f8e7d6c5b', color: 'blue', online: true, lastSeen: null }} folder="/Users/me/projects/kestrel" worktree="/Users/me/projects/kestrel" moved={1}>
        <BotAskOver bot={bot({ asks: [ask] })} session={s} now={6_000} />
      </SessionFilesHost>,
    );
    await settle();
    expect(engine.sent('session_file_stat')).toEqual([{ key: KEY, files: [{ cursor: 5_000, n: BOT_SAID, path: PLAN }] }]);
    expect(el.querySelector('.ca-botask-context a.ca-md-a')?.textContent).toBe('the plan');
  });
});
