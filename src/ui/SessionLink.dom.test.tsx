// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import { createRoot, type Root } from 'react-dom/client';
import { act, engine, settle } from '../testing/dom';
import * as fx from '../testing/fixtures';
import type { ArchivedEntry, ArchivedPage, ArchivedQuery, Board, BotItem, DeviceView, Lane, Session } from '../types';
import { BotConversation } from './BotConversation';
import { useCardHost, useLiveSession } from './cardHost';
import { ImagesFrom } from './DescriptionEditor';
import { Markdown } from './Markdown';
import { MAX_ARCHIVED_LINKS, resetArchivedLinkCache, usePrLinks } from './PrLink';

// A bot's conversation watches its view's height with ResizeObserver, which jsdom omits.
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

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

  it('enforces exact-then-prefix ambiguity across live + archived and falls back to matchKey for key-shaped prefixes', async () => {
    const liveHit = fx.session({ key: 'claude:work:abc111', id: 'abc111', title: 'Live ABC' });
    const archHit = fx.session({ key: 'claude:work:abc222', id: 'abc222', title: 'Archived ABC', archived: true });
    const keyPrefHit = fx.session({ key: 'claude:work:pref999', id: 'pref999', title: 'Key Prefix Target', archived: true });
    const lane = archLane();
    const liveLane = fx.lane({ id: '/r/app', sessions: [liveHit] });

    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }): ArchivedPage => {
      if (args.query?.keys) {
        const items = args.query.keys.flatMap((k) => (k === archHit.key ? [{ lane, session: archHit }] : k === keyPrefHit.key ? [{ lane, session: keyPrefHit }] : []));
        return { items, total: items.length };
      }
      const m = args.query?.matchKey;
      if (m === 'abc') return { items: [{ lane, session: archHit }], total: 1 };
      if (m === 'claude:work:pref') return { items: [{ lane, session: keyPrefHit }], total: 1 };
      return { items: [], total: 0 };
    });

    const board = fx.board({ lanes: [liveLane], archivedCounts: { Northwind: 2 }, archivedRev: 1 });
    function Host() {
      usePrLinks([], board.lanes, { showSession: () => {}, openSession: () => {}, sessionMenu: () => {}, prMenu: () => {} }, board);
      return <Markdown text="ambig: codealong://session/abc · exact: codealong://session/claude:work:abc111 · keypref: codealong://session/claude:work:pref" />;
    }

    const el = mount(<Host />);
    await settle();

    const links = [...el.querySelectorAll<HTMLAnchorElement>('a.ca-sesslink')];
    expect(links.map((a) => a.textContent)).toEqual(['Live ABC', 'Key Prefix Target']);
    // `/abc` matched both live `abc111` and archived `abc222`, so it stayed plain text.
    expect(el.textContent).toContain('ambig: codealong://session/abc');
  });

  it('keeps an ambiguous archived prefix unresolved even when a neighboring full-key link hydrates one candidate', async () => {
    const a1 = fx.session({ key: 'claude:claude:abc111', id: 'abc111', title: 'Archived One', archived: true });
    const a2 = fx.session({ key: 'claude:claude:abc222', id: 'abc222', title: 'Archived Two', archived: true });
    const lane = archLane();

    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }): ArchivedPage => {
      if (args.query?.keys) {
        const items = args.query.keys.includes(a1.key) ? [{ lane, session: a1 }] : [];
        return { items, total: items.length };
      }
      if (args.query?.matchKey === 'abc') {
        return {
          items: [
            { lane, session: a1 },
            { lane, session: a2 },
          ],
          total: 2,
        };
      }
      return { items: [], total: 0 };
    });

    const board = fx.board({ lanes: [], archivedCounts: { Northwind: 2 }, archivedRev: 1 });
    function Host() {
      usePrLinks([], [], { showSession: () => {}, openSession: () => {}, sessionMenu: () => {}, prMenu: () => {} }, board);
      return <Markdown text={`full: codealong://session/${a1.key} · short: codealong://session/abc`} />;
    }

    const el = mount(<Host />);
    await settle();

    const links = [...el.querySelectorAll<HTMLAnchorElement>('a.ca-sesslink')];
    expect(links.map((a) => a.textContent)).toEqual(['Archived One']);
    expect(el.textContent).toContain('short: codealong://session/abc');
  });

  it('hydrates local archived links through the floating-card CardBoard path (useLiveSession + useCardHost)', async () => {
    const live = fx.session({ key: 'claude:claude:card-live', title: 'Card host session' });
    const liveLane = fx.lane({ id: '/r/app', project: 'Northwind', sessions: [live] });
    const arch = fx.session({ key: 'claude:claude:card-arch-1', title: 'Archived in card', archived: true });
    const lane = archLane();

    engine.answer('desktop_pins', () => []);
    engine.answer('get_board', () => fx.board({ lanes: [liveLane], archivedCounts: { Northwind: 1 }, archivedRev: 1 }));
    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }): ArchivedPage => {
      const items = (args.query?.keys ?? []).includes(arch.key) ? [{ lane, session: arch }] : [];
      return { items, total: items.length };
    });

    function CardView() {
      const liveState = useLiveSession({ lane: liveLane, session: live }, true);
      useCardHost({ sessionKey: live.key, live: liveState, apps: undefined, terminal: 'Terminal', away: () => {} });
      return <Markdown text={`codealong://session/${arch.key}`} />;
    }

    const el = mount(<CardView />);
    await settle();

    expect(engine.sent('archived_sessions')).toHaveLength(1);
    expect(el.querySelector('a.ca-sesslink')?.textContent).toBe('Archived in card');
  });

  it('re-validates remote archived links when the owning peer reconnects with local archivedRev constant', async () => {
    const remote = fx.session({ key: '@mini:claude:claude:reconn-1', title: 'Mini Reconnected', archived: true });
    const lane = archLane('@mini:/r/app');
    let online = false;

    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }): ArchivedPage => {
      const items = online && (args.query?.keys ?? []).includes(remote.key) ? [{ lane, session: remote }] : [];
      return { items, total: items.length };
    });

    const mkPeer = (isOnline: boolean): DeviceView =>
      ({
        key: 'mini-key',
        short: 'mini',
        name: 'Mini',
        color: 'blue',
        online: isOnline,
        via: null,
        since: null,
        lastSeen: null,
        remoteControl: true,
        app: '0.48.0',
        linkedBack: true,
        loading: false,
        usage: [],
        kind: 'mac',
        archivedOnDemand: true,
        archivedCounts: isOnline ? { Northwind: 1 } : {},
        archivedRev: isOnline ? 1 : 0,
      }) as DeviceView;

    const board = fx.board({ lanes: [], archivedCounts: {}, archivedRev: 5 });
    function Host({ peer, show }: { peer: DeviceView; show: boolean }) {
      usePrLinks([], [], { showSession: () => {}, openSession: () => {}, sessionMenu: () => {}, prMenu: () => {} }, board, [], [peer]);
      return show ? <Markdown text={`codealong://session/${remote.key}`} /> : null;
    }

    // 1. Peer offline: miss cached against offline peer rev.
    const el = mount(<Host peer={mkPeer(false)} show />);
    await settle();
    expect(engine.sent('archived_sessions')).toHaveLength(1);
    expect(el.querySelector('a.ca-sesslink')).toBeNull();

    // 2. Unmount, peer reconnects while local archivedRev stays 5, then remount: re-queries and resolves.
    online = true;
    act(() => root!.render(<Host peer={mkPeer(true)} show={false} />));
    await settle();
    act(() => root!.render(<Host peer={mkPeer(true)} show />));
    await settle();
    expect(engine.sent('archived_sessions')).toHaveLength(2);
    expect(el.querySelector('a.ca-sesslink')?.textContent).toBe('Mini Reconnected');
  });

  it('bounds cached archived entries and checks so old unmounted links are evicted', async () => {
    const lane = archLane();
    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }): ArchivedPage => {
      const items = (args.query?.keys ?? []).map((k) => ({ lane, session: fx.session({ key: k, title: `Title ${k}`, archived: true }) }));
      return { items, total: items.length };
    });

    const board = fx.board({ lanes: [], archivedCounts: { Northwind: MAX_ARCHIVED_LINKS + 5 }, archivedRev: 1 });
    function Host({ keys }: { keys: string[] }) {
      usePrLinks([], [], { showSession: () => {}, openSession: () => {}, sessionMenu: () => {}, prMenu: () => {} }, board);
      return <Markdown text={keys.map((k) => `codealong://session/${k}`).join(' ')} />;
    }

    const firstKey = 'claude:claude:bound-0';
    const el = mount(<Host keys={[firstKey]} />);
    await settle();
    expect(el.querySelector('a.ca-sesslink')?.textContent).toBe(`Title ${firstKey}`);
    const callsAfterFirst = engine.sent('archived_sessions').length;

    // Browse past MAX_ARCHIVED_LINKS distinct other keys so `firstKey` is evicted from the bounded cache.
    const others = Array.from({ length: MAX_ARCHIVED_LINKS + 2 }, (_, i) => `claude:claude:bound-${i + 1}`);
    act(() => root!.render(<Host keys={others} />));
    await settle();

    // Revisiting `firstKey` re-fetches instead of hitting an unbounded cache.
    const callsBeforeRevisit = engine.sent('archived_sessions').length;
    expect(callsBeforeRevisit).toBeGreaterThan(callsAfterFirst);
    act(() => root!.render(<Host keys={[firstKey]} />));
    await settle();
    expect(engine.sent('archived_sessions').length).toBe(callsBeforeRevisit + 1);
    expect(el.querySelector('a.ca-sesslink')?.textContent).toBe(`Title ${firstKey}`);
  });

  it('pins mounted archived links above MAX_ARCHIVED_LINKS (both full keys and prefixes) without evicting or refetch-looping', async () => {
    const lane = archLane();
    const prefTarget = fx.session({ key: 'claude:claude:uniqpref-9999', id: 'uniqpref-9999', title: 'Pinned Prefix 257', archived: true });
    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }): ArchivedPage => {
      if (args.query?.matchKey === 'uniqpref') return { items: [{ lane, session: prefTarget }], total: 1 };
      const items = (args.query?.keys ?? []).map((k) => ({ lane, session: fx.session({ key: k, title: `Pinned ${k}`, archived: true }) }));
      return { items, total: items.length };
    });

    const board = fx.board({ lanes: [], archivedCounts: { Northwind: MAX_ARCHIVED_LINKS + 2 }, archivedRev: 1 });
    function Host({ targets }: { targets: string[] }) {
      usePrLinks([], [], { showSession: () => {}, openSession: () => {}, sessionMenu: () => {}, prMenu: () => {} }, board);
      return <Markdown text={targets.map((k) => `codealong://session/${k}`).join(' ')} />;
    }

    const base = Array.from({ length: MAX_ARCHIVED_LINKS }, (_, i) => `claude:claude:pin-${i}`);
    const el = mount(<Host targets={base} />);
    await settle();
    expect(el.querySelectorAll('a.ca-sesslink')).toHaveLength(MAX_ARCHIVED_LINKS);
    const callsAtCap = engine.sent('archived_sessions').length;

    // Appending a 257th mounted link by unique prefix pins and resolves it without evicting it or looping.
    act(() => root!.render(<Host targets={[...base, 'uniqpref']} />));
    await settle();
    await settle();
    expect(el.querySelectorAll('a.ca-sesslink')).toHaveLength(MAX_ARCHIVED_LINKS + 1);
    expect([...el.querySelectorAll('a.ca-sesslink')].some((a) => a.textContent === 'Pinned Prefix 257')).toBe(true);
    expect(engine.sent('archived_sessions')).toHaveLength(callsAtCap + 1);
    expect((engine.sent('archived_sessions')[callsAtCap] as { query?: ArchivedQuery }).query?.matchKey).toBe('uniqpref');

    // Appending a 258th mounted link by full key also keeps all 258 resolved and stops.
    const extra = `claude:claude:pin-${MAX_ARCHIVED_LINKS}`;
    act(() => root!.render(<Host targets={[...base, 'uniqpref', extra]} />));
    await settle();
    await settle();
    expect(el.querySelectorAll('a.ca-sesslink')).toHaveLength(MAX_ARCHIVED_LINKS + 2);
    expect(engine.sent('archived_sessions')).toHaveLength(callsAtCap + 2);
    expect((engine.sent('archived_sessions')[callsAtCap + 1] as { query?: ArchivedQuery }).query?.keys).toEqual([extra]);
  });

  it('keeps local prefix links as fallback while archive lookup is pending or fails, resolving only once confirmed unique', async () => {
    const liveAmbig = fx.session({ key: 'claude:work:abc111', id: 'abc111', title: 'Live ABC' });
    const liveUniq = fx.session({ key: 'claude:work:uniq111', id: 'uniq111', title: 'Live Uniq' });
    const archAmbig = fx.session({ key: 'claude:work:abc222', id: 'abc222', title: 'Archived ABC', archived: true });
    const liveLane = fx.lane({ id: '/r/app', sessions: [liveAmbig, liveUniq] });
    const lane = archLane();

    const resolvers = new Map<string, (page: ArchivedPage) => void>();
    const rejectors = new Map<string, (err: Error) => void>();
    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }) => {
      const m = args.query?.matchKey ?? '';
      return new Promise<ArchivedPage>((resolve, reject) => {
        resolvers.set(m, resolve);
        rejectors.set(m, reject);
      });
    });

    const board = fx.board({ lanes: [liveLane], archivedCounts: { Northwind: 1 }, archivedRev: 1 });
    function Host({ text }: { text: string }) {
      usePrLinks([], board.lanes, { showSession: () => {}, openSession: () => {}, sessionMenu: () => {}, prMenu: () => {} }, board);
      return <Markdown text={text} />;
    }

    // 1. While matchKey is pending: neither prefix link is prematurely clickable.
    const el = mount(<Host text="codealong://session/abc · codealong://session/uniq" />);
    await settle();
    expect(el.querySelectorAll('a.ca-sesslink')).toHaveLength(0);

    // 2. When `/abc` rejects, it stays fallback text rather than falling through to live `abc111`.
    rejectors.get('abc')?.(new Error('timeout'));
    // When `/uniq` confirms no archived conflict, it resolves to `Live Uniq`.
    resolvers.get('uniq')?.({ items: [], total: 0 });
    await settle();
    expect([...el.querySelectorAll('a.ca-sesslink')].map((a) => a.textContent)).toEqual(['Live Uniq']);
    expect(el.textContent).toContain('codealong://session/abc');

    // 3. Even if `/abc` later retries on rev bump and resolves `[abc222]`, it stays fallback.
    act(() => {
      const b2 = fx.board({ lanes: [liveLane], archivedCounts: { Northwind: 1 }, archivedRev: 2 });
      root!.render(
        (() => {
          function Host2() {
            usePrLinks([], b2.lanes, { showSession: () => {}, openSession: () => {}, sessionMenu: () => {}, prMenu: () => {} }, b2);
            return <Markdown text="codealong://session/abc" />;
          }
          return <Host2 />;
        })(),
      );
    });
    await settle();
    resolvers.get('abc')?.({ items: [{ lane, session: archAmbig }], total: 1 });
    await settle();
    expect(el.querySelectorAll('a.ca-sesslink')).toHaveLength(0);
  });

  it('prefers a local archived session over a live peer session with the same unqualified id', async () => {
    const localArch = fx.session({ key: 'claude:claude:same111', id: 'same111', title: 'Local Archived Same', archived: true });
    const peerLive = fx.session({ key: '@mini:claude:claude:same111', id: 'same111', title: 'Mini Live Same' });
    const peerOnly = fx.session({ key: '@mini:claude:claude:onlypeer', id: 'onlypeer', title: 'Mini Only Peer' });
    const peerLane = fx.lane({ id: '@mini:/r/app', sessions: [peerLive, peerOnly] });
    const lane = archLane();

    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }): ArchivedPage => {
      if (args.query?.keys) {
        const items = args.query.keys.includes(localArch.key) ? [{ lane, session: localArch }] : [];
        return { items, total: items.length };
      }
      if (args.query?.matchKey === 'same111') return { items: [{ lane, session: localArch }], total: 1 };
      return { items: [], total: 0 };
    });

    const board = fx.board({ lanes: [], archivedCounts: { Northwind: 1 }, archivedRev: 1 });
    function Host({ text }: { text: string }) {
      usePrLinks([], [], { showSession: () => {}, openSession: () => {}, sessionMenu: () => {}, prMenu: () => {} }, board, [peerLane]);
      return <Markdown text={text} />;
    }

    // 1. Unqualified `same111` queries local archive and resolves local archived (not Mini),
    //    while `onlypeer` falls back to Mini after local archive confirms a miss.
    const el = mount(<Host text="same: codealong://session/same111 · peer: codealong://session/onlypeer" />);
    await settle();
    expect([...el.querySelectorAll<HTMLAnchorElement>('a.ca-sesslink')].map((a) => [a.getAttribute('href'), a.textContent])).toEqual([
      [`codealong://session/${localArch.key}`, 'Local Archived Same'],
      [`codealong://session/${peerOnly.key}`, 'Mini Only Peer'],
    ]);

    // 2. Even if a neighboring full-key link hydrates local `same111` first, unqualified `same111` still picks local.
    resetArchivedLinkCache();
    act(() => root!.render(<Host text={`full: codealong://session/${localArch.key} · short: codealong://session/same111`} />));
    await settle();
    expect([...el.querySelectorAll<HTMLAnchorElement>('a.ca-sesslink')].map((a) => [a.getAttribute('href'), a.textContent])).toEqual([
      [`codealong://session/${localArch.key}`, 'Local Archived Same'],
      [`codealong://session/${localArch.key}`, 'Local Archived Same'],
    ]);
  });

  it('returns a mounted bare-ID link to fallback text when archivedRev bumps and matchKey confirms a miss', async () => {
    const target = fx.session({ key: 'claude:claude:baregone-1', id: 'baregone-1', title: 'Bare Gone', archived: true });
    const lane = archLane();
    let present = true;

    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }): ArchivedPage => {
      if (present && args.query?.matchKey === 'baregone-1') return { items: [{ lane, session: target }], total: 1 };
      return { items: [], total: 0 };
    });

    function Host({ rev }: { rev: number }) {
      const board = fx.board({ lanes: [], archivedCounts: { Northwind: 1 }, archivedRev: rev });
      usePrLinks([], [], { showSession: () => {}, openSession: () => {}, sessionMenu: () => {}, prMenu: () => {} }, board);
      return <Markdown text="codealong://session/baregone-1" />;
    }

    const el = mount(<Host rev={1} />);
    await settle();
    expect(el.querySelector('a.ca-sesslink')?.textContent).toBe('Bare Gone');

    // Session disappears at rev 2: matchKey returns empty and the link must revert to fallback text.
    present = false;
    act(() => root!.render(<Host rev={2} />));
    await settle();
    expect(el.querySelector('a.ca-sesslink')).toBeNull();
    expect(el.textContent).toBe('codealong://session/baregone-1');
  });
});
