// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import type { ReactNode } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { act, engine, settle } from '../testing/dom';
import { botAddress } from '../botConversation';
import * as fx from '../testing/fixtures';
import { BOT_SAID, type BotEntry, type BotItem, type DeviceView, type FileAt, type TranscriptItem } from '../types';
import { BotAskOver } from './BotAsk';
import { BotConversation } from './BotConversation';
import { BotPanel } from './BotFace';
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

  it('has its conversation there at once as you come back to it, what’s new coming in after', async () => {
    const at = (n: number, text: string): BotEntry => ({ kind: 'post', at: n, session: KEY, n: 7, text });
    const words = (el: Element) => ['Anything due', 'Two reviews', 'Both done'].filter((w) => el.textContent?.includes(w));
    await said([at(1_000, 'Anything due: no.'), at(2_000, 'Two reviews came in.')]);
    act(() => root?.unmount());
    let land: (page: unknown) => void = () => {};
    engine.answer('bot_conversation', () => new Promise((r) => (land = r)));
    const el = await show(<BotConversation bot={bot({ said: 9_100 })} session={s} now={9_500} onShowSession={() => {}} />);
    expect(words(el)).toEqual(['Anything due', 'Two reviews']);
    // Its last page, from the second on: the first stays.
    await act(async () => land({ start: 1, entries: [at(2_000, 'Two reviews came in.'), at(3_000, 'Both done.')] }));
    await settle();
    expect(words(el)).toEqual(['Anything due', 'Two reviews', 'Both done']);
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

  it('has them come, from its folder too, and open while it has no session', async () => {
    engine.answer('session_picture', () => PNG);
    engine.answer('session_files', { bundles: [] });
    const names: Record<string, string> = { 'out/hero.png': '/Users/me/projects/kestrel/out/hero.png', [LOOKS]: LOOKS };
    engine.answer('session_file_stat', (args: Record<string, unknown>) => (args.files as FileAt[]).map((at) => (names[at.path] ? { path: names[at.path], shown: names[at.path], name: names[at.path].split('/').pop(), kind: 'file', size: 9, changed: 1 } : null)));
    engine.answer('session_file_pull', { got: 9, size: 9, path: '/Users/me/Library/Application Support/Codealong/fetched/x/hero.png' });
    engine.answer('bot_conversation', { start: 0, entries: [{ kind: 'post', at: 1_000, session: KEY, n: 7, text: `![Looks](${LOOKS})\n\n![Hero](out/hero.png)` }] });
    const lane = fx.lane({ id: `${MINI}/w/kestrel`, path: '/w/kestrel', project: 'Kestrel', callsign: 'main' });
    const none = fx.session({ key: `bot:${MINI}b-kes`, title: 'Kestrel', bot: { ...s.bot!, current: false } });
    const device = { short: MINI.slice(1, -1), key: 'mini', name: 'Mini', color: 'blue', kind: 'mac', online: true, linkedBack: true, remoteControl: true, delegation: true, lastSeen: null } as unknown as DeviceView;
    const el = await show(<BotPanel bot={bot({ session: undefined, said: 1_000, folder: '' })} session={none} lane={lane} device={device} now={6_000} usage={[]} lanes={[lane]} onEdit={() => {}} report={{ error: () => {}, info: () => {} }} />);
    await settle();
    expect(engine.sent('session_file_stat').every((a) => a.key === BOT)).toBe(true);
    const shown = [...el.querySelectorAll<HTMLButtonElement>('.ca-botconv .ca-md-img .ca-desc-img')];
    expect(shown.map((b) => [b.title, b.disabled])).toEqual([[`Open ${LOOKS}`, false], ['Open /Users/me/projects/kestrel/out/hero.png', false]]);
    act(() => shown[0].click());
    await settle();
    expect(document.body.querySelector('.ca-fileview .ca-fileview-title')?.textContent).toBe('looks.png');
  });

  it('shows the files it put in front of you above what it says of them, each opening from its machine', async () => {
    const TOUR = '/Users/me/projects/kestrel/tour.html';
    const PLAN = '/Users/me/projects/kestrel/plan.html';
    engine.answer('session_files', { bundles: [] });
    engine.answer('session_file_stat', (args: Record<string, unknown>) => (args.files as FileAt[]).map((at) => ({ path: at.path, shown: at.path, name: at.path.split('/').pop(), kind: 'file', size: 9, changed: 1 })));
    engine.answer('bot_conversation', {
      start: 0,
      entries: [
        // On the machine it was on before: only named.
        { kind: 'reply', at: 1_000, session: '@1a2b3c4d5e:claude:claude:kestrel-3', n: 3, text: 'The first plan.', handed: [{ at: 900, sent: { files: [PLAN], caption: 'The first plan' } }] },
        { kind: 'you', at: 2_000, text: 'Show me the tour.' },
        { kind: 'reply', at: 3_000, session: KEY, n: 7, text: 'It’s open above.', handed: [{ at: 2_500, sent: { files: [TOUR], caption: 'The tour, as a page' } }] },
      ],
    });
    const el = await show(
      <SessionFilesHost sessionKey={KEY} device={{ name: 'Mini', short: '9f8e7d6c5b', color: 'blue', online: true, lastSeen: null }} folder="/Users/me/projects/kestrel" worktree="/Users/me/projects/kestrel" moved={1}>
        <BotConversation bot={bot({ said: 9_000 })} session={s} now={9_500} onShowSession={() => {}} />
      </SessionFilesHost>,
    );
    await settle();
    expect(engine.sent('session_file_stat')).toEqual([{ key: KEY, files: [{ cursor: 3_000, n: BOT_SAID, path: TOUR }] }]);
    const cards = [...el.querySelectorAll('.ca-present')];
    expect(cards.map((c) => c.querySelector('.ca-present-caption')?.textContent)).toEqual(['The first plan', 'The tour, as a page']);
    act(() => cards[0].querySelector<HTMLButtonElement>('.ca-fileline')!.click());
    expect(document.body.querySelector('.ca-fileview')).toBeNull();
    act(() => cards[1].querySelector<HTMLButtonElement>('.ca-fileline')!.click());
    expect(document.body.querySelector('.ca-fileview .ca-fileview-title')?.textContent).toBe('tour.html');
    const reply = [...el.querySelectorAll('.ca-botconv-said')].find((x) => x.textContent?.includes('It’s open above.'))!;
    expect(cards[1].compareDocumentPosition(reply) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    // Its reply says when, so the card doesn't.
    expect(cards[1].closest('.ca-botconv-said')?.querySelector('.ca-botconv-foot')).toBeNull();
  });

  it('goes through all of a card’s files where the list of its session now hasn’t got them', async () => {
    const at = (name: string) => `/Users/me/projects/kestrel/${name}.png`;
    const file = (path: string) => ({ path, shown: path, name: path.split('/').pop()!, kind: 'file' as const, size: 9, changed: 1 });
    engine.answer('session_files', { bundles: [{ cursor: 40, n: 1, at: 8_000, caption: 'Today’s', files: [file(at('today'))] }] });
    engine.answer('session_file_stat', (args: Record<string, unknown>) => (args.files as FileAt[]).map((f) => file(f.path)));
    engine.answer('session_file_pull', { got: 9, size: 9, path: '/fetched/x.png' });
    // Handed over in a session of its another has taken over from.
    engine.answer('bot_conversation', { start: 0, entries: [{ kind: 'reply', at: 3_000, session: `${MINI}claude:claude:kestrel-5`, n: 5, text: 'Both looks.', handed: [{ at: 2_500, sent: { files: [at('light'), at('dark')], caption: 'Both looks, side by side' } }] }] });
    const el = await show(
      <SessionFilesHost sessionKey={KEY} device={{ name: 'Mini', short: '9f8e7d6c5b', color: 'blue', online: true, lastSeen: null }} folder="/Users/me/projects/kestrel" worktree="/Users/me/projects/kestrel" moved={1}>
        <BotConversation bot={bot({ said: 9_000 })} session={s} now={9_500} onShowSession={() => {}} />
      </SessionFilesHost>,
    );
    await settle();
    act(() => [...el.querySelectorAll<HTMLButtonElement>('.ca-present button')].find((b) => b.textContent === 'Open all')!.click());
    await settle();
    const preview = () => document.body.querySelector('.ca-fileview')!;
    const title = () => preview().querySelector('.ca-fileview-title')?.textContent;
    expect([...preview().querySelectorAll('.ca-fileview-group > :first-child')].map((g) => g.textContent)).toEqual(['Both looks, side by side', 'Today’s']);
    expect(title()).toBe('light.png');
    act(() => void preview().dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true, cancelable: true })));
    await settle();
    expect(title()).toBe('dark.png');
  });

  it('shows a file as its reply about it is written, from its session’s record', async () => {
    engine.answer('session_page', {
      items: [
        { at: 7_000, kind: 'you', text: 'Show me', failed: false, cursor: 400, n: 0 },
        { at: 8_000, kind: 'tool', id: 't1', text: 'Bash', sent: { files: [LOOKS], caption: 'Both looks' }, failed: false, cursor: 512, n: 1 },
        { at: 8_100, kind: 'result', id: 't1', text: '', output: '', failed: false, cursor: 600, n: 0 },
      ],
      before: null,
      after: 900,
    });
    engine.answer('session_stream', null);
    const el = await said([{ kind: 'you', at: 7_000, session: KEY, n: 7, text: 'Show me' }], { ...s, status: 'working', lastPromptAt: 7_000 });
    expect(el.querySelector('.is-writing .ca-present-caption')?.textContent).toBe('Both looks');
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
