// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import { createRoot, type Root } from 'react-dom/client';
import { act, engine, settle } from '../testing/dom';
import * as fx from '../testing/fixtures';
import type { ArchivedEntry, ArchivedPage, ArchivedQuery, Board, BotItem, Lane, Session } from '../types';
import { BotConversation } from './BotConversation';
import { ImagesFrom } from './DescriptionEditor';
import { Markdown } from './Markdown';
import { resetArchivedLinkCache, usePrLinks } from './PrLink';

let root: Root | null = null;
let hostEl: HTMLDivElement | null = null;

afterEach(() => {
  act(() => root?.unmount());
  hostEl?.remove();
  root = null;
  hostEl = null;
  resetArchivedLinkCache();
});

const archLane = (id = '/r/infra'): Lane => fx.lane({ id, repo: 'northwind-infra', callsign: 'northwind-infra', project: 'Northwind', sessions: [] });

function mount(el: React.ReactElement): HTMLDivElement {
  hostEl = document.body.appendChild(document.createElement('div'));
  root = createRoot(hostEl);
  act(() => root!.render(el));
  return hostEl;
}

describe('SessionLink archived hydration', () => {
  it('batches archived bot `about` session links into one archived_sessions call and renders clickable titles', async () => {
    const devops = fx.session({ key: 'claude:claude:11111111-aaaa-4b9a-9f0a-29131b7ebc07', title: 'Northwind DevOps', archived: true, status: 'error' });
    const security = fx.session({ key: 'claude:claude:22222222-bbbb-40c2-b014-c24724362400', title: 'Northwind Security', archived: true, status: 'stopped' });
    const lane = archLane();
    const botSession = fx.session({ key: 'claude:claude2:proj-now', title: 'Northwind Project', bot: { id: 'b-proj', slug: 'northwind-project', name: 'Northwind Project', n: 5, current: true, paused: false } });
    const liveLane = fx.lane({ id: '/r/northwind', project: 'Northwind', sessions: [botSession] });
    const bot = { id: 'b-proj', slug: 'northwind-project', name: 'Northwind Project', n: 5, said: 2_000, past: [] } as unknown as BotItem;

    engine.answer('bot_conversation', () => ({
      start: 0,
      entries: [
        { kind: 'post', at: 1_000, session: botSession.key, n: 4, text: 'DevOps waits on move.', about: [devops.key] },
        { kind: 'post', at: 2_000, session: botSession.key, n: 4, text: 'Security waits on move.', about: [security.key] },
      ],
    }));
    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }): ArchivedPage => {
      const byKey = new Map<string, ArchivedEntry>([
        [devops.key, { lane, session: devops }],
        [security.key, { lane, session: security }],
      ]);
      const items = (args.query?.keys ?? []).map((k) => byKey.get(k)).filter((x): x is ArchivedEntry => !!x);
      return { items, total: items.length };
    });

    const shown: { lane: Lane; session: Session }[] = [];
    const board = fx.board({ lanes: [liveLane], archivedCounts: { Northwind: 2 }, archivedRev: 1 });
    function App({ b }: { b: Board }) {
      usePrLinks([], b.lanes, { showSession: (l, s) => shown.push({ lane: l, session: s }), openSession: () => {}, sessionMenu: () => {}, prMenu: () => {} }, b);
      return <BotConversation bot={bot} session={botSession} now={3_000} />;
    }

    const el = mount(<App b={board} />);
    await settle();

    // Both archived keys were hydrated in a single batched IPC call.
    const calls = engine.sent('archived_sessions');
    expect(calls).toHaveLength(1);
    expect(((calls[0] as { query?: ArchivedQuery }).query?.keys ?? []).slice().sort()).toEqual([devops.key, security.key].sort());

    // Raw codealong://session/... strings are replaced by resolved clickable session links.
    const links = [...el.querySelectorAll<HTMLAnchorElement>('.ca-botconv-about a.ca-sesslink')];
    expect(links.map((a) => a.textContent)).toEqual(['Northwind DevOps', 'Northwind Security']);
    expect(el.textContent).not.toContain('codealong://session/');

    // Clicking a resolved archived session link reveals it.
    act(() => links[0].click());
    expect(shown).toEqual([{ lane, session: devops }]);

    // Re-rendering at the same archivedRev reuses the cache with zero extra IPC calls.
    act(() => root!.render(<App b={{ ...board }} />));
    await settle();
    expect(engine.sent('archived_sessions')).toHaveLength(1);
  });

  it('skips archived_sessions before board loads, when local archive is empty, or when the session is live', async () => {
    const live = fx.session({ key: 'claude:claude:live-1', title: 'Live work' });
    const liveLane = fx.lane({ id: '/r/app', sessions: [live] });
    const actions = { showSession: () => {}, openSession: () => {}, sessionMenu: () => {}, prMenu: () => {} };

    function Host({ board, text }: { board: Board | null; text: string }) {
      usePrLinks([], board?.lanes ?? [], actions, board);
      return <Markdown text={text} />;
    }

    // 1. Before board arrives: 0 calls.
    mount(<Host board={null} text="See codealong://session/claude:claude:arch-1" />);
    await settle();
    expect(engine.sent('archived_sessions')).toHaveLength(0);

    // 2. Board loaded with no archived sessions (archivedRev 0, no archivedCounts): 0 calls.
    act(() => root!.render(<Host board={fx.board({ lanes: [liveLane], archivedRev: 0 })} text="See codealong://session/claude:claude:arch-1" />));
    await settle();
    expect(engine.sent('archived_sessions')).toHaveLength(0);

    // 3. Live session with non-empty archive: 0 calls.
    act(() => root!.render(<Host board={fx.board({ lanes: [liveLane], archivedCounts: { App: 5 }, archivedRev: 1 })} text="See codealong://session/claude:claude:live-1" />));
    await settle();
    expect(engine.sent('archived_sessions')).toHaveLength(0);
  });

  it('resolves unique archived short-id links via matchKey and leaves ambiguous ones as fallback', async () => {
    const unique = fx.session({ key: 'claude:claude:aaa11111-bbbb', id: 'aaa11111-bbbb', title: 'Unique archived', archived: true });
    const dup1 = fx.session({ key: 'claude:claude:ddd22222-1111', id: 'ddd22222-1111', title: 'Dup one', archived: true });
    const dup2 = fx.session({ key: 'claude:claude:ddd22222-2222', id: 'ddd22222-2222', title: 'Dup two', archived: true });
    const lane = archLane();

    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }): ArchivedPage => {
      const m = args.query?.matchKey;
      if (m === 'aaa11111') return { items: [{ lane, session: unique }], total: 1 };
      if (m === 'ddd22222') return { items: [{ lane, session: dup1 }, { lane, session: dup2 }], total: 2 };
      return { items: [], total: 0 };
    });

    const board = fx.board({ lanes: [], archivedCounts: { Northwind: 3 }, archivedRev: 1 });
    function Host() {
      usePrLinks([], [], { showSession: () => {}, openSession: () => {}, sessionMenu: () => {}, prMenu: () => {} }, board);
      return <Markdown text="codealong://session/aaa11111 and codealong://session/ddd22222" />;
    }

    const el = mount(<Host />);
    await settle();

    const links = [...el.querySelectorAll<HTMLAnchorElement>('a.ca-sesslink')];
    expect(links.map((a) => a.textContent)).toEqual(['Unique archived']);
    expect(el.textContent).toContain('codealong://session/ddd22222');
  });

  it('resolves remote archived sessions in a linked Mac’s transcript via @<short> prefix', async () => {
    const remote = fx.session({ key: '@mini:claude:claude:rem-arch-1', title: 'Mini archived task', archived: true });
    const lane = archLane('@mini:/r/app');

    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }): ArchivedPage => {
      const hit = (args.query?.keys ?? []).includes(remote.key) ? [{ lane, session: remote }] : [];
      return { items: hit, total: hit.length };
    });

    const board = fx.board({ lanes: [], archivedRev: 0 });
    function Host() {
      usePrLinks([], [], { showSession: () => {}, openSession: () => {}, sessionMenu: () => {}, prMenu: () => {} }, board);
      return (
        <ImagesFrom.Provider value="mini">
          <Markdown text="codealong://session/claude:claude:rem-arch-1" />
        </ImagesFrom.Provider>
      );
    }

    const el = mount(<Host />);
    await settle();

    expect(engine.sent('archived_sessions')).toHaveLength(1);
    expect((engine.sent('archived_sessions')[0] as { query?: ArchivedQuery }).query?.keys).toEqual(['@mini:claude:claude:rem-arch-1']);
    expect(el.querySelector('a.ca-sesslink')?.textContent).toBe('Mini archived task');
  });

  it('re-validates on archivedRev bump, recovers from transient errors, and lets unarchived live sessions win', async () => {
    const key = 'claude:claude:evol-1';
    const lane = archLane();
    let mode: 'fail' | 'v1' | 'v2' | 'gone' = 'fail';

    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }): ArchivedPage => {
      if (mode === 'fail') throw new Error('server busy');
      if (mode === 'gone' || !(args.query?.keys ?? []).includes(key)) return { items: [], total: 0 };
      const title = mode === 'v1' ? 'Archived v1' : 'Archived v2';
      return { items: [{ lane, session: fx.session({ key, title, archived: true }) }], total: 1 };
    });

    const actions = { showSession: () => {}, openSession: () => {}, sessionMenu: () => {}, prMenu: () => {} };
    function Host({ board }: { board: Board }) {
      usePrLinks([], board.lanes, actions, board);
      return <Markdown text={`codealong://session/${key}`} />;
    }

    // 1. Transient error at rev 1: stays fallback, does NOT retry-loop on re-render at same rev.
    const el = mount(<Host board={fx.board({ lanes: [], archivedCounts: { Northwind: 1 }, archivedRev: 1 })} />);
    await settle();
    expect(engine.sent('archived_sessions')).toHaveLength(1);
    expect(el.querySelector('a.ca-sesslink')).toBeNull();
    act(() => root!.render(<Host board={fx.board({ lanes: [], archivedCounts: { Northwind: 1 }, archivedRev: 1 })} />));
    await settle();
    expect(engine.sent('archived_sessions')).toHaveLength(1);

    // 2. archivedRev bumps to 2: retries and resolves v1.
    mode = 'v1';
    act(() => root!.render(<Host board={fx.board({ lanes: [], archivedCounts: { Northwind: 1 }, archivedRev: 2 })} />));
    await settle();
    expect(engine.sent('archived_sessions')).toHaveLength(2);
    expect(el.querySelector('a.ca-sesslink')?.textContent).toBe('Archived v1');

    // 3. archivedRev bumps to 3 with renamed title: updates to v2.
    mode = 'v2';
    act(() => root!.render(<Host board={fx.board({ lanes: [], archivedCounts: { Northwind: 1 }, archivedRev: 3 })} />));
    await settle();
    expect(el.querySelector('a.ca-sesslink')?.textContent).toBe('Archived v2');

    // 4. Session is unarchived onto live board.lanes: live title wins immediately without extra fetch.
    const live = fx.session({ key, title: 'Back live', archived: false });
    const callsBefore = engine.sent('archived_sessions').length;
    act(() => root!.render(<Host board={fx.board({ lanes: [fx.lane({ id: '/r/infra', sessions: [live] })], archivedCounts: {}, archivedRev: 4 })} />));
    await settle();
    expect(el.querySelector('a.ca-sesslink')?.textContent).toBe('Back live');
    expect(engine.sent('archived_sessions')).toHaveLength(callsBefore);

    // 5. Session disappears from live and archive at rev 5: reverts to raw fallback.
    mode = 'gone';
    act(() => root!.render(<Host board={fx.board({ lanes: [], archivedCounts: { Northwind: 1 }, archivedRev: 5 })} />));
    await settle();
    expect(el.querySelector('a.ca-sesslink')).toBeNull();
    expect(el.textContent).toBe(`codealong://session/${key}`);
  });
});
