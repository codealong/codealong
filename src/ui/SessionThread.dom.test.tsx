// @vitest-environment jsdom
import { beforeAll, describe, expect, it } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import { createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { lane, session } from '../testing/fixtures';
import { boardView, BY_CODEALONG, observe, type Ahead } from '../ahead';
import type { Session, TranscriptItem, TranscriptPage } from '../types';
import { scrolledIn, SessionThread } from './SessionThread';

beforeAll(() => {
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
});

const item = (cursor: number, kind: TranscriptItem['kind'], text: string, extra: Partial<TranscriptItem> = {}): TranscriptItem => ({
  at: 1_700_000_000_000 + cursor * 1000,
  kind,
  text,
  failed: false,
  cursor,
  n: 0,
  ...extra,
});

describe('a conversation you come back to', () => {
  const s = session({ key: 'claude:claude:back', status: 'idle', live: true });
  const show = async () => {
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => root.render(createElement(SessionThread, { session: s, now: 1_700_000_500_000, onOpen: () => {}, fallback: null })));
    const atOnce = host.textContent ?? '';
    for (let i = 0; i < 4; i++) await settle();
    return {
      host,
      atOnce,
      close: () => {
        act(() => root.unmount());
        host.remove();
      },
    };
  };

  it('is there at once as it was, and then as its record has it now, its rows the ones it had', async () => {
    engine.answer('session_newer', () => ({ items: [], before: null, after: 30 }));
    engine.answer('session_stream', () => null);
    engine.answer('session_page', () => ({ items: [item(0, 'you', 'Check the build.'), item(10, 'agent', 'It passes.')], before: null, after: 20 }));
    const first = await show();
    expect(first.atOnce).not.toContain('It passes.');
    expect(first.host.textContent).toContain('It passes.');
    first.close();
    let land: (p: TranscriptPage) => void = () => {};
    engine.answer('session_page', () => new Promise<TranscriptPage>((r) => (land = r)));
    const again = await show();
    expect(again.atOnce).toContain('It passes.');
    expect(again.host.querySelector('.ca-reading')).toBeNull();
    const row = again.host.querySelector('.is-agent');
    await act(async () => land({ items: [item(10, 'agent', 'It passes.'), item(20, 'you', 'Deploy it.'), item(30, 'agent', 'It’s deployed.')], before: 10, after: 40 }));
    for (let i = 0; i < 4; i++) await settle();
    // What came before the page read now is kept too: nothing goes as it lands.
    expect(again.host.querySelectorAll('.ca-thread-said')).toHaveLength(4);
    expect(again.host.textContent).toContain('It’s deployed.');
    expect(again.host.querySelector('.is-agent')).toBe(row);
    again.close();
  });
});

describe('scrolledIn', () => {
  const el = { scrollTop: 100, scrollHeight: 1_000, clientHeight: 300 };
  it('leaves the view where you scrolled it with what’s new below, and keeps its place where rows went from above', () => {
    const kept = [item(0, 'you', 'Check the build.'), item(10, 'agent', 'It passes.')];
    expect(scrolledIn(kept, [...kept, item(20, 'agent', 'Deployed.')], el)).toBeNull();
    expect(scrolledIn(kept, [item(90, 'you', 'And now?'), item(100, 'agent', 'Done.')], el)).toEqual({ kind: 'keep', fromEnd: 900 });
  });
});

describe('SessionThread orchestrator loading and pinned prompt', () => {
  it('loads all quiet pages automatically and never pins a folded schedule start over the note', async () => {
    const schedulePrompt = 'You’re Codealong’s orchestrator.\n\nThis comes from the schedule “Codealong orchestrator”: run for “iOS parity”.';
    const pages: Record<string, TranscriptPage> = {
      null: {
        items: [item(300, 'codealong', 'Run 3'), item(310, 'agent', '—')],
        before: 200,
        after: 320,
      },
      '200': {
        items: [item(200, 'codealong', 'Run 2'), item(210, 'agent', '—')],
        before: 100,
        after: 320,
      },
      '100': {
        items: [item(0, 'you', schedulePrompt), item(10, 'agent', '—')],
        before: null,
        after: 320,
      },
    };
    const requested: (number | null)[] = [];
    engine.answer('session_page', (args: Record<string, unknown>) => {
      const before = (args.before as number | null | undefined) ?? null;
      requested.push(before);
      return pages[String(before)];
    });
    engine.answer('session_newer', () => ({ items: [], before: null, after: 320 }));
    engine.answer('session_stream', () => null);

    const orch = session({
      key: 'antigravity:antigravity:orch-quiet',
      status: 'idle',
      orchestrator: { schedule: 's-orch', project: 'Codealong' },
    });
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => {
      root.render(createElement(SessionThread, { session: orch, now: 1_700_000_500_000, onOpen: () => {}, fallback: null }));
    });
    // Let page 1 -> auto loadOlder page 2 -> auto loadOlder page 3 settle.
    for (let i = 0; i < 6; i++) await settle();

    // Every earlier page was loaded automatically (not blocked by loading.current still true in .finally).
    expect(requested).toContain(null);
    expect(requested).toContain(200);
    expect(requested).toContain(100);
    // All 3 quiet runs folded into a single note, with no "Loading earlier…" left behind.
    expect(host.querySelector('.ca-thread-start')).toBeNull();
    expect(host.querySelector('.ca-thread-note')?.textContent).toBe('Looked 3 times: nothing new');
    // The folded schedule start prompt must NOT be pinned over the note.
    expect(host.querySelector('.ca-thread-pinned')).toBeNull();

    act(() => root.unmount());
  });

  it('skips an orchestrator’s opening schedule prompt during lookBack, while still pinning a real user prompt', async () => {
    const schedulePrompt = 'You’re Codealong’s orchestrator.\n\nThis comes from the schedule “Codealong orchestrator”: run for “iOS parity”.';
    const userPrompt = 'Can you check the release branch too?';
    const mountWithPages = async (key: string, pageMap: Record<string, TranscriptPage>) => {
      engine.answer('session_page', (args: Record<string, unknown>) => pageMap[String((args.before as number | null | undefined) ?? null)]);
      engine.answer('session_newer', () => ({ items: [], before: null, after: 400 }));
      engine.answer('session_stream', () => null);
      const orch = session({ key, status: 'idle', orchestrator: { schedule: 's-orch', project: 'Codealong' } });
      const host = document.body.appendChild(document.createElement('div'));
      const root = createRoot(host);
      act(() => {
        root.render(createElement(SessionThread, { session: orch, now: 1_700_000_500_000, onOpen: () => {}, fallback: null }));
      });
      // Make the scroller taller than the viewport so place() does not auto-load page 2.
      const scroller = host.querySelector<HTMLElement>('.ca-thread')!;
      Object.defineProperty(scroller, 'clientHeight', { value: 400, configurable: true });
      Object.defineProperty(scroller, 'scrollHeight', { value: 2000, configurable: true });
      for (let i = 0; i < 6; i++) await settle();
      const pinned = host.querySelector('.ca-thread-pintext')?.textContent ?? null;
      act(() => root.unmount());
      host.remove();
      return pinned;
    };

    const pinnedSchedule = await mountWithPages('antigravity:antigravity:orch-sched', {
      null: { items: [item(200, 'codealong', 'Run 2'), item(210, 'agent', 'Something new to report.')], before: 100, after: 400 },
      '100': { items: [item(0, 'you', schedulePrompt), item(10, 'agent', '—')], before: null, after: 400 },
    });
    expect(pinnedSchedule).toBeNull();

    const pinnedUser = await mountWithPages('antigravity:antigravity:orch-user', {
      null: { items: [item(200, 'codealong', 'Run 2'), item(210, 'agent', 'Something new to report.')], before: 100, after: 400 },
      '100': { items: [item(0, 'you', schedulePrompt), item(10, 'agent', '—'), item(50, 'you', userPrompt), item(60, 'agent', 'Checked.')], before: null, after: 400 },
    });
    expect(pinnedUser).toBe(userPrompt);
  });
});

describe('SessionThread brief', () => {
  const REVIEW = 'Review pull request #7 in acme/web, “Add teams” (https://github.com/acme/web/pull/7), by gwen: it merges teams into main.\n\nIts whole diff is in [pr-7.diff](files/b/pr-7.diff).\n\nFocus on what blocks merge.';
  const mount = async (key: string, more: Partial<Session>, opening: string) => {
    engine.answer('session_page', () => ({ items: [item(0, 'you', opening), item(10, 'agent', 'Nothing blocks merge.'), item(20, 'you', 'And the docs?'), item(30, 'agent', 'Fine too.')], before: null, after: 40 }));
    engine.answer('session_newer', () => ({ items: [], before: null, after: 40 }));
    engine.answer('session_stream', () => null);
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => {
      root.render(createElement(SessionThread, { session: session({ key, status: 'idle', ...more }), now: 1_700_000_500_000, onOpen: () => {}, fallback: null }));
    });
    for (let i = 0; i < 4; i++) await settle();
    return { host, close: () => (act(() => root.unmount()), host.remove()) };
  };
  const bubbles = (host: HTMLElement) => [...host.querySelectorAll('.ca-thread-you')].map((el) => el.textContent);

  it('shows Codealong’s, for its review of a PR, as a card saying which, with the whole a click away', async () => {
    const { host, close } = await mount('claude:claude:brief-review', { helper: { pr: 'acme/web#7' } }, REVIEW);
    const card = host.querySelector<HTMLElement>('.ca-msgcard.is-brief')!;
    expect(card.querySelector('.ca-msgcard-title')?.textContent).toBe('Codealong asked for a review');
    expect(card.querySelector('.ca-msgcard-start')?.textContent).toContain('#7 Add teams');
    expect(card.querySelector('.ca-msgcard-start')?.textContent).toContain('pr-7.diff');
    expect(card.querySelector<HTMLElement>('.ca-msgcard-body')!.hidden).toBe(true);
    // What you wrote after it is yours still, and the only prompt there is to go back to.
    expect(bubbles(host)).toEqual(['And the docs?']);
    expect(host.querySelectorAll('[data-prompt]').length).toBe(1);
    act(() => card.querySelector<HTMLElement>('.ca-msgcard-head')!.click());
    expect(card.querySelector<HTMLElement>('.ca-msgcard-body')!.hidden).toBe(false);
    expect(card.querySelector('.ca-msgcard-start')).toBeNull();
    expect(card.textContent).toContain('Focus on what blocks merge.');
    close();
  });

  it('shows another session’s, by whose it is, and leaves a session of yours as it was', async () => {
    const helper = await mount('claude:claude:brief-helper', { helper: { parent: 'claude:claude:gone' }, origin: { key: 'claude:claude:gone', how: 'started' } }, 'Check the diff.');
    expect(helper.host.querySelector('.ca-msgcard.is-brief .ca-msgcard-title')?.textContent).toBe('Brief from another session');
    expect(helper.host.querySelector('.ca-msgcard.is-brief .ca-msgcard-body')?.textContent).toContain('Check the diff.');
    expect(bubbles(helper.host)).toEqual(['And the docs?']);
    helper.close();
    // One you started and put under a bot is a helper of the bot's, with a prompt of yours.
    const yours = await mount('claude:claude:brief-none', { helper: { parent: 'bot:b-1' } }, REVIEW);
    expect(yours.host.querySelector('.ca-msgcard')).toBeNull();
    expect(bubbles(yours.host).length).toBe(2);
    yours.close();
  });
});

describe('SessionThread call left without a result', () => {
  // A conversation moved on (handoff.rs) while it waited on a call carries the call without its
  // result; with another call before it, the folded view's run must not count it as run.
  it('keeps it out of the folded run and says it has no result', async () => {
    engine.answer('session_page', () => ({
      items: [item(0, 'you', 'Deploy it.'), item(10, 'agent', 'Building first.'), item(20, 'tool', 'Bash · `make build`', { id: 'built' }), item(30, 'result', 'ok', { id: 'built', output: 'ok' }), item(40, 'tool', 'Bash · `make deploy`', { id: 'deploy' })],
      before: null,
      after: 50,
    }));
    engine.answer('session_newer', () => ({ items: [], before: null, after: 50 }));
    engine.answer('session_stream', () => null);
    const moved = session({ key: 'claude:claude2:moved-copy', status: 'needs', asks: true, hosted: true });
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => {
      root.render(createElement(SessionThread, { session: moved, now: 1_700_000_500_000, onOpen: () => {}, fallback: null }));
    });
    for (let i = 0; i < 4; i++) await settle();

    const unrun = host.querySelector('.ca-thread-unrun');
    expect(unrun?.textContent).toBe('No result');
    expect(unrun?.closest('.ca-thread-tool')?.textContent).toContain('make deploy');
    expect(host.querySelector('.ca-thread-asks')).toBeNull();

    act(() => root.unmount());
    host.remove();
  });
});

describe('SessionThread copy read on back into the session it was copied from', () => {
  // A copy Claude Code wrote from a compaction on starts there, and its pages go on back into the
  // session it was copied from (transcript.rs `EARLIER`), whose messages come marked as theirs.
  it('shows what was said before the compaction above it, with Fork from here and Rewind only on the copy’s own', async () => {
    const EARLIER = 2 ** 44;
    const back = EARLIER + 500;
    const before = (n: number) => ({ at: 1_699_999_000_000 + n * 1000, earlier: true });
    const asked = [{ question: 'Which alerts?', header: 'Alerts', options: [{ label: 'All' }, { label: 'New' }], multiSelect: false }];
    const pages: Record<string, TranscriptPage> = {
      null: {
        items: [item(10, 'note', 'The conversation was compacted here'), item(20, 'agent', 'Two alerts, both handled.'), item(30, 'you', 'Anything new?'), item(40, 'agent', 'Nothing new.')],
        before: back,
        after: 50,
      },
      [String(back)]: {
        items: [
          item(EARLIER + 100, 'you', 'Check the guard', before(1)),
          item(EARLIER + 200, 'agent', 'The guard holds.', before(2)),
          item(EARLIER + 300, 'tool', 'AskUserQuestion', { ...before(3), id: 'q1', questions: asked }),
          item(EARLIER + 310, 'result', '', { ...before(4), id: 'q1', answers: { 'Which alerts?': ['All'] } }),
          item(EARLIER + 400, 'you', 'Now the alerts', before(5)),
        ],
        before: null,
        after: 50,
      },
    };
    const requested: (number | null)[] = [];
    engine.answer('session_page', (args: Record<string, unknown>) => {
      const at = (args.before as number | null | undefined) ?? null;
      requested.push(at);
      return pages[String(at)];
    });
    engine.answer('session_newer', () => ({ items: [], before: null, after: 50 }));
    engine.answer('session_stream', () => null);
    const copy = session({ key: 'claude:claude2:resumed-copy', status: 'idle' });
    const menus: string[][] = [];
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => {
      root.render(
        createElement(SessionThread, {
          session: copy,
          now: 1_700_000_500_000,
          onOpen: () => {},
          fallback: null,
          onMenu: (spec) => menus.push(spec.flatMap((m) => (m === 'separator' ? [] : [m.label]))),
          onFork: () => {},
          onRewind: () => {},
        }),
      );
    });
    // The copy's page is too short to scroll, so the one before it is read at once.
    for (let i = 0; i < 6; i++) await settle();

    expect(requested).toEqual([null, back]);
    const text = host.textContent ?? '';
    expect(text.indexOf('Check the guard')).toBeGreaterThan(-1);
    expect(text.indexOf('Now the alerts')).toBeLessThan(text.indexOf('The conversation was compacted here'));
    expect(host.querySelector('.ca-thread-start')).toBeNull();
    // Each message's right-click menu, by its words.
    const menuOf = (words: string) => {
      const said = [...host.querySelectorAll('.ca-thread-said')].find((el) => el.textContent?.includes(words));
      expect(said, words).toBeTruthy();
      menus.length = 0;
      act(() => said?.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true })));
      return menus[0] ?? [];
    };
    expect(menuOf('Nothing new.')).toContain('Fork from here');
    expect(menuOf('The guard holds.')).not.toContain('Fork from here');
    expect(menuOf('Anything new?')).toContain('Fork from here');
    expect(menuOf('Now the alerts')).not.toContain('Fork from here');
    expect(menuOf('Check the guard')).not.toContain('Fork from here');
    expect(menuOf('Alerts').some((label) => label.startsWith('Rewind'))).toBe(false);

    act(() => root.unmount());
    host.remove();
  });
});

describe('SessionThread hosted ACP queued prompts and Writing deduplication', () => {
  it('suppresses duplicate Writing text already in the transcript and renders hosted queued messages after the turn with Edit and Remove', async () => {
    const recordedReply = 'PR #321’s merge-queue CI run is actively running; waiting for scripts/land.sh to complete.';
    engine.answer('session_page', () => ({
      items: [item(0, 'you', 'Land PR #321.'), item(10, 'agent', recordedReply)],
      before: null,
      after: 20,
    }));
    engine.answer('session_newer', () => ({ items: [], before: null, after: 20 }));
    engine.answer('session_stream', () => ({ key: 'antigravity:antigravity:s1', text: recordedReply, tool: null }));

    const working = session({
      key: 'antigravity:antigravity:s1',
      harness: 'antigravity',
      account: 'antigravity',
      status: 'working',
      hosted: true,
      steerable: false,
      queuedAt: 1_700_000_400_000,
      queued: [{ id: 'acp-q-1', at: 1_700_000_400_000, text: 'How much work remains here?' }],
    });
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => {
      root.render(createElement(SessionThread, { session: working, now: 1_700_000_500_000, onOpen: () => {}, fallback: null, answeredBelow: true }));
    });
    // LiveReply flushes streamed text on the next animation frame (liveReply.ts `nextFrame`), so
    // wait for a frame rather than only `setTimeout(0)` turns, which can finish before jsdom's rAF.
    const frame = () => act(() => new Promise<void>((r) => requestAnimationFrame(() => r())));
    for (let i = 0; i < 6; i++) await settle();
    await frame();
    await settle();

    // The exact text already in the transcript must not be duplicated by Writing.
    const agentBubbles = [...host.querySelectorAll('.ca-thread-said.is-agent')];
    expect(agentBubbles).toHaveLength(1);
    expect(agentBubbles[0].textContent).toContain(recordedReply);
    expect(agentBubbles[0].textContent).not.toContain('Writing');

    // Hosted ACP queued message renders after the turn, says how long it has been queued and until when, and offers Edit + Remove without Send now.
    const queued = host.querySelector('.ca-thread-said.is-ahead[data-prompt="queued:acp-q-1"]');
    expect(queued).not.toBeNull();
    expect(queued?.textContent).toContain('How much work remains here?');
    expect(queued?.querySelector('.ca-thread-meta .ca-meta')?.textContent).toBe('Queued 1m, until this turn ends');
    expect(queued?.querySelector('.ca-thread-sendnow')).toBeNull();
    expect(queued?.querySelector('.ca-thread-editheld')).not.toBeNull();
    expect(queued?.querySelector('.ca-thread-unqueue')).not.toBeNull();

    // A genuinely new streaming reply still renders in Writing, above the queued prompt.
    act(() => {
      engine.emit('hosted-stream', { key: 'antigravity:antigravity:s1', text: 'CI just finished and PR #321 landed.', tool: null });
    });
    await frame();
    await settle();
    const afterStream = [...host.querySelectorAll('.ca-thread-said')];
    const writingIdx = afterStream.findIndex((el) => el.textContent?.includes('CI just finished'));
    const queuedIdx = afterStream.findIndex((el) => el.getAttribute('data-prompt') === 'queued:acp-q-1');
    expect(writingIdx).toBeGreaterThan(0);
    expect(queuedIdx).toBeGreaterThan(writingIdx);

    act(() => root.unmount());
    host.remove();
  });

  it('offers Send now with hosted tooltip on a steerable hosted Claude queued message and invokes session_steer', async () => {
    engine.answer('session_page', () => ({ items: [item(0, 'you', 'Start work.')], before: null, after: 10 }));
    engine.answer('session_newer', () => ({ items: [], before: null, after: 10 }));
    engine.answer('session_stream', () => ({ key: 'claude:claude:h1', text: '', tool: null }));
    const steered: unknown[] = [];
    engine.answer('session_steer', (args: unknown) => {
      steered.push(args);
      return 'Sent into the turn it’s taking.';
    });

    const working = session({
      key: 'claude:claude:h1',
      harness: 'claude',
      account: 'claude',
      status: 'working',
      hosted: true,
      steerable: true,
      queuedAt: 1_700_000_400_000,
      queued: [{ id: 'acp-q-9', at: 1_700_000_400_000, text: 'Use the dropdown instead.' }],
    });
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => {
      root.render(createElement(SessionThread, { session: working, now: 1_700_000_500_000, onOpen: () => {}, fallback: null, answeredBelow: true }));
    });
    for (let i = 0; i < 6; i++) await settle();

    const queued = host.querySelector('.ca-thread-said.is-ahead[data-prompt="queued:acp-q-9"]');
    expect(queued).not.toBeNull();
    const btn = queued?.querySelector('.ca-thread-sendnow') as HTMLButtonElement | null;
    expect(btn).not.toBeNull();
    expect(btn?.title).toMatch(/^Send now: into the turn it’s taking, rather than once this turn ends\. ⌃⏎ in the empty box /);

    act(() => btn?.click());
    await settle();
    expect(steered).toEqual([{ key: 'claude:claude:h1', id: 'acp-q-9' }]);

    act(() => root.unmount());
    host.remove();
  });

  it('shows a held message of Codealong’s own as its card, queued, with Send now and Remove but no Edit', async () => {
    engine.answer('session_page', () => ({ items: [item(0, 'you', 'Start work.')], before: null, after: 10 }));
    engine.answer('session_newer', () => ({ items: [], before: null, after: 10 }));
    engine.answer('session_stream', () => ({ key: 'claude:claude:h3', text: '', tool: null }));
    // A PR's news held while the turn runs showed as a bubble of yours (2026-12-05).
    const said = 'On your PR #7 “Fix it” (https://github.com/o/r/pull/7):\n- ken approved it.\nReady to merge. Not a go-ahead to merge.';
    const glance = { about: 'pr' as const, pr: { number: 7, title: 'Fix it', url: 'https://github.com/o/r/pull/7' }, parts: [{ line: 'ken approved it' }] };
    const working = session({
      key: 'claude:claude:h3',
      harness: 'claude',
      account: 'claude',
      status: 'working',
      hosted: true,
      steerable: true,
      queuedAt: 1_700_000_400_000,
      queued: [{ id: 'acp-q-5', at: 1_700_000_400_000, text: `[Codealong · PR news · not from your user; reply here]\n${said}`, own: { said, glance } }],
    });
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => {
      root.render(createElement(SessionThread, { session: working, now: 1_700_000_500_000, onOpen: () => {}, fallback: null, answeredBelow: true }));
    });
    for (let i = 0; i < 6; i++) await settle();

    expect(host.querySelector('[data-prompt="queued:acp-q-5"]')).toBeNull();
    expect(host.textContent).not.toContain('not from your user; reply here');
    const card = host.querySelector('.ca-msgcard');
    expect(card?.textContent).toContain('ken approved');
    expect(card?.querySelector('.ca-msgcard-head > .ca-meta')?.textContent).toBe('Queued 1m');
    expect(card?.querySelector('.ca-thread-sendnow')).not.toBeNull();
    expect(card?.querySelector('.ca-thread-unqueue')).not.toBeNull();
    expect(card?.querySelector('.ca-thread-editheld')).toBeNull();
    act(() => card?.querySelector<HTMLElement>('.ca-msgcard-head')?.click());
    expect(card?.querySelector('.ca-msgcard-body')?.textContent).toContain('Not a go-ahead to merge.');

    act(() => root.unmount());
    host.remove();
  });

  it('shows another session’s held message as its card on one line, queued, with Send now and Remove but no Edit', async () => {
    engine.answer('session_page', () => ({ items: [item(0, 'you', 'Start work.')], before: null, after: 10 }));
    engine.answer('session_newer', () => ({ items: [], before: null, after: 10 }));
    engine.answer('session_stream', () => ({ key: 'claude:claude:h2', text: '', tool: null }));
    const byline = 'This message is from another agent, “Bot settings” (Claude Code on claude, session claude:claude:boss), sent with `codealong session send --fyi`; it isn’t from your user.';
    const said = 'Heads-up: I’m on `BotDialog.tsx`.\n\n- The face row loses its labels.';
    const working = session({
      key: 'claude:claude:h2',
      harness: 'claude',
      account: 'claude',
      status: 'working',
      hosted: true,
      steerable: true,
      queuedAt: 1_700_000_400_000,
      queued: [
        { id: 'acp-q-7', at: 1_700_000_400_000, text: `${byline}\n\n${said}`, said, from: 'Bot settings', fromKey: 'claude:claude:boss', fyi: true },
        { id: 'acp-q-8', at: 1_700_000_400_001, text: 'Use the dropdown instead.' },
      ],
    });
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => {
      root.render(createElement(SessionThread, { session: working, now: 1_700_000_500_000, onOpen: () => {}, fallback: null, answeredBelow: true }));
    });
    for (let i = 0; i < 6; i++) await settle();

    // Not a bubble of yours, nor its byline anywhere.
    expect(host.querySelector('[data-prompt="queued:acp-q-7"]')).toBeNull();
    expect(host.textContent).not.toContain('This message is from another agent');
    const card = host.querySelector('.ca-msgcard');
    expect(card?.querySelector('.ca-msgcard-named, .ca-sesslink')?.textContent).toBe('Bot settings');
    expect(card?.querySelector('.ca-msgcard-fyi')?.textContent).toBe('FYI');
    expect(card?.querySelector('.ca-msgcard-said')?.textContent).toBe('Heads-up: I’m on BotDialog.tsx. - The face row loses its labels.');
    // Closed, the whole of it waits under its line; a click on the line opens it.
    expect(card?.querySelector<HTMLElement>('.ca-msgcard-body')?.hidden).toBe(true);
    const state = card?.querySelector<HTMLElement>('.ca-msgcard-head > .ca-meta');
    expect(state?.textContent).toBe('Queued 1m');
    expect(state?.title).toBe('Queued until this turn ends');
    expect(card?.querySelector('.ca-thread-sendnow')).not.toBeNull();
    expect(card?.querySelector('.ca-thread-unqueue')).not.toBeNull();
    expect(card?.querySelector('.ca-thread-editheld')).toBeNull();
    act(() => card?.querySelector<HTMLElement>('.ca-msgcard-head')?.click());
    expect(card?.querySelector<HTMLElement>('.ca-msgcard-body')?.hidden).toBe(false);
    expect(card?.querySelector('.ca-msgcard-body')?.textContent).toContain('The face row loses its labels.');
    // Yours after it is still yours, with Edit.
    const yours = host.querySelector('.ca-thread-said.is-ahead[data-prompt="queued:acp-q-8"]');
    expect(yours?.querySelector('.ca-thread-editheld')).not.toBeNull();

    // Sent into the turn, it stays that agent's card on its way, never a bubble of yours.
    let steer: (said: string) => void = () => {};
    engine.answer('session_steer', () => new Promise<string>((r) => (steer = r)));
    act(() => card?.querySelector<HTMLButtonElement>('.ca-thread-sendnow')?.click());
    await settle();
    const going = [...host.querySelectorAll('.ca-msgcard')];
    expect(going).toHaveLength(1);
    expect(going[0].querySelector('.ca-msgcard-head > .ca-meta')?.textContent).toBe('Sending…');
    expect(going[0].querySelector('.ca-msgcard-fyi')?.textContent).toBe('FYI');
    expect(host.querySelectorAll('.ca-thread-said.is-ahead.is-you')).toHaveLength(1);
    expect(host.textContent).not.toContain('This message is from another agent');
    await act(async () => {
      steer('Sent into the turn it’s taking.');
      await settle();
    });
    expect(host.querySelector('.ca-msgcard .ca-msgcard-head > .ca-meta')?.textContent).toBe('Sent');

    act(() => root.unmount());
    host.remove();
  });
});

describe('SessionThread message the session shows no sign of', () => {
  const sent = (key: string, text: string, at: number): Ahead => ({ id: `other:${key}`, change: { kind: 'send', key, text, working: false, starts: true }, at, doneAt: at + 500, shownAt: null });

  // The session's thread, idle since well before another window sent it something a minute ago.
  const thread = async (s: Session, items: TranscriptItem[]) => {
    engine.answer('session_page', () => ({ items, before: null, after: 10 }));
    engine.answer('session_newer', () => ({ items: [], before: null, after: 10 }));
    engine.answer('session_stream', () => null);
    observe(boardView(Date.now(), [[lane({ sessions: [s] })]]));
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    const show = (now: Session) =>
      act(() => {
        root.render(createElement(SessionThread, { session: now, now: Date.now(), onOpen: () => {}, fallback: null, answeredBelow: true }));
      });
    show(s);
    // The window hears other windows' changes once its listening is set up.
    for (let i = 0; i < 20 && engine.listening('ahead') === 0; i++) await settle();
    for (let i = 0; i < 6; i++) await settle();
    return {
      host,
      show,
      close: () => {
        act(() => root.unmount());
        host.remove();
      },
    };
  };
  const idle = (over: Partial<Session>) => session({ status: 'idle', statusSince: Date.now() - 600_000, lastPromptAt: Date.now() - 600_000, live: true, ...over });
  const send = async (s: Session, text: string) => {
    act(() => engine.emit('ahead', { from: 'other', put: sent(s.key, text, Date.now() - 60_000) }));
    for (let i = 0; i < 6; i++) await settle();
  };
  const forget = (s: Session) => {
    act(() => engine.emit('ahead', { from: 'other', drop: `other:${s.key}` }));
    observe({ boardAt: null, find: () => undefined });
  };
  const opens = (host: HTMLElement) => [...host.querySelectorAll('button')].some((b) => b.textContent === 'Open to check');

  it('offers to open a session in its terminal to look for it there, and not one Codealong runs, whose conversation is this', async () => {
    const inTerminal = idle({ key: 'claude:claude:t1', hosted: false });
    const terminal = await thread(inTerminal, [item(0, 'you', 'Start work.')]);
    expect(engine.listening('ahead')).toBeGreaterThan(0);
    await send(inTerminal, 'Also the docs');
    expect(terminal.host.textContent).toContain('Not in the session yet');
    expect(opens(terminal.host)).toBe(true);
    terminal.close();
    forget(inTerminal);

    const run = idle({ key: 'claude:claude:t2', hosted: true });
    const hosted = await thread(run, [item(0, 'you', 'Start work.')]);
    await send(run, 'Also the docs');
    expect(hosted.host.textContent).toContain('Not in the session yet');
    expect(hosted.host.textContent).toContain('It may not have reached it.');
    expect(opens(hosted.host)).toBe(false);
    hosted.close();
    forget(run);
  });

  it('shows your answers to its questions as given, as they show once the record has them', async () => {
    const s = session({ key: 'claude:claude:t6', status: 'working', statusSince: Date.now() - 60_000, live: true });
    const at = Date.now();
    const questions = [{ question: 'Which region?', header: 'Region', options: [] }];
    const t = await thread(s, [item(0, 'you', 'Start work.')]);
    act(() => engine.emit('ahead', { from: 'other', put: { id: 'other:answers', at, doneAt: null, shownAt: null, change: { kind: 'send', key: s.key, text: '', working: true, starts: false, given: { answers: { 'Which region?': ['West', 'East'] }, questions } } } }));
    for (let i = 0; i < 6; i++) await settle();
    const going = t.host.querySelector('.ca-thread-said.is-ahead');
    expect(going?.querySelector('.ca-thread-answers')?.textContent).toBe('RegionWest, East');
    expect(going?.querySelector('.ca-thread-meta .ca-meta')?.textContent).toBe('Sending…');
    // Its record has them: they show from there, once.
    engine.answer('session_newer', () => ({ items: [item(20, 'tool', 'Asks', { id: 'q', questions }), item(21, 'result', '', { id: 'q', at: at + 500, answers: { 'Which region?': ['West', 'East'] } })], before: null, after: 30 }));
    engine.answer('session_page', () => ({ items: [], before: null, after: 30 }));
    act(() => engine.emit('ahead', { from: 'other', put: { id: 'other:answers', at, doneAt: at + 100, shownAt: null, change: { kind: 'send', key: s.key, text: '', working: true, starts: false, given: { answers: { 'Which region?': ['West', 'East'] }, questions } } } }));
    t.show({ ...s, lastActivity: at + 500 });
    for (let i = 0; i < 6; i++) await settle();
    expect(t.host.querySelector('.is-ahead')).toBeNull();
    expect(t.host.querySelectorAll('.ca-thread-answers').length).toBe(1);
    t.close();
    act(() => engine.emit('ahead', { from: 'other', drop: 'other:answers' }));
  });

  it('shows an answer Codex has as your next message once, though its agent has replied already', async () => {
    const s = session({ key: 'codex:codex:t8', harness: 'codex', status: 'working', statusSince: Date.now() - 60_000, live: true });
    const at = Date.now();
    const questions = [{ question: 'Which region?', header: null, options: [], multiSelect: false }];
    const t = await thread(s, [item(0, 'you', 'Ask me something.')]);
    act(() => engine.emit('ahead', { from: 'other', put: { id: 'other:picked', at, doneAt: at + 100, shownAt: null, change: { kind: 'send', key: s.key, text: '', working: true, starts: false, given: { answers: { 'Which region?': 'West' }, questions } } } }));
    for (let i = 0; i < 6; i++) await settle();
    expect(t.host.querySelector('.ca-thread-said.is-ahead .ca-thread-meta .ca-meta')?.textContent).toBe('Sent');
    engine.answer('session_newer', () => ({ items: [item(20, 'you', '> Which region?\n\nWest', { at: at + 400 }), item(21, 'agent', 'West it is!', { at: at + 1_900 })], before: null, after: 30 }));
    t.show({ ...s, status: 'unread', lastActivity: at + 1_900 });
    for (let i = 0; i < 6; i++) await settle();
    expect(t.host.querySelector('.is-ahead')).toBeNull();
    expect([...t.host.querySelectorAll('.ca-thread-said')].filter((row) => row.textContent?.includes('Which region?'))).toHaveLength(1);
    t.close();
    act(() => engine.emit('ahead', { from: 'other', drop: 'other:picked' }));
  });

  it('has a prompt go on as the same row once the record has it, its words and pictures drawn already', async () => {
    const s = session({ key: 'claude:claude:t7', status: 'idle', statusSince: Date.now() - 60_000, live: true });
    const at = Date.now();
    const t = await thread(s, [item(0, 'you', 'Start work.')]);
    act(() => engine.emit('ahead', { from: 'other', put: { id: 'other:same', at, doneAt: at, shownAt: null, change: { kind: 'send', key: s.key, text: 'Also the docs', working: false, starts: true } } }));
    for (let i = 0; i < 4; i++) await settle();
    const row = t.host.querySelector('.ca-thread-said.is-ahead');
    const words = row?.querySelector('.ca-thread-you');
    expect(row?.querySelector('.ca-thread-meta .ca-meta')?.textContent).toBe('Sent');
    engine.answer('session_newer', () => ({ items: [item(20, 'you', 'Also the docs', { at: at + 400 })], before: null, after: 30 }));
    t.show({ ...s, lastActivity: at + 500 });
    for (let i = 0; i < 6; i++) await settle();
    const rows = [...t.host.querySelectorAll('.ca-thread-said.is-you')];
    expect(rows).toHaveLength(2);
    expect(rows[1]).toBe(row);
    expect(row?.querySelector('.ca-thread-you')).toBe(words);
    expect(row?.classList.contains('is-ahead')).toBe(false);
    expect(row?.getAttribute('data-prompt')).toBe('20:0');
    // And goes on as it once the message has gone from what's on its way.
    act(() => engine.emit('ahead', { from: 'other', drop: 'other:same' }));
    t.show({ ...s, lastActivity: at + 900 });
    for (let i = 0; i < 4; i++) await settle();
    expect(t.host.querySelectorAll('.ca-thread-said.is-you')[1]).toBe(row);
    t.close();
  });

  it('says how long one its harness holds without listing it has waited, as a listed one does', async () => {
    // Antigravity's command line says only when it took something to hold (`queuedAt`), never what.
    const at = Date.now() - 6 * 60_000 - 20_000;
    const s = session({ key: 'antigravity:antigravity:t4', harness: 'antigravity', account: 'antigravity', status: 'working', statusSince: at - 60_000, live: true, queuedAt: at });
    const t = await thread(s, [item(0, 'you', 'Start work.')]);
    act(() => engine.emit('ahead', { from: 'other', put: sent(s.key, 'Then the docs', at) }));
    for (let i = 0; i < 6; i++) await settle();
    const held = t.host.querySelector('.ca-thread-said.is-ahead');
    expect(held?.textContent).toContain('Then the docs');
    expect(held?.querySelector('.ca-thread-meta .ca-meta')?.textContent).toBe('Queued 6m, until this turn ends');
    t.close();
    forget(s);
  });

  it('takes one of Codealong’s own, sent into the turn, as gone in once its record has it as Codealong’s', async () => {
    const news = 'On your PR #7: ken approved it.';
    const run = idle({ key: 'claude:claude:t3', hosted: true });
    // Before its record has it, it's there, and shows no sign of having gone in.
    const before = await thread(run, [item(0, 'you', 'Start work.')]);
    await send(run, `${BY_CODEALONG}\n\n${news}`);
    expect(before.host.querySelector('.ca-thread-said.is-ahead')).not.toBeNull();
    expect(before.host.textContent).toContain('Not in the session yet');
    before.close();
    // With Codealong's message in the record from just after it was sent, it's gone in.
    const after = await thread(run, [item(0, 'you', 'Start work.'), { ...item(1, 'codealong', news), at: Date.now() - 59_000 }]);
    expect(after.host.querySelector('.ca-thread-said.is-ahead')).toBeNull();
    expect(after.host.textContent).not.toContain('Not in the session yet');
    after.close();
    forget(run);
  });
});

describe('a bot’s session’s record', () => {
  it('marks the replies that went to you in its conversation, and no other words of the agent’s', async () => {
    engine.answer('session_page', () => ({
      items: [
        item(0, 'you', 'Anything new?'),
        item(1, 'agent', 'Nothing since this morning.'),
        item(2, 'you', 'What was the last deploy?'),
        item(3, 'tool', 'Bash', { input: 'gh run list' }),
        item(4, 'agent', 'The last deploy was **a9f4de8c**.'),
        // A turn something else woke it for, which ends in the same words as the reply.
        item(5, 'codealong', 'Deploy watch'),
        item(6, 'agent', 'The last deploy was **a9f4de8c**.'),
      ],
      before: null,
      after: 7,
    }));
    engine.answer('session_newer', () => ({ items: [], before: null, after: 7 }));
    engine.answer('session_stream', () => null);
    const s = session({ key: 'claude:claude:bot-said', status: 'idle' });
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => root.render(createElement(SessionThread, { session: s, now: 1_700_000_500_000, onOpen: () => {}, fallback: null, toYou: new Map([['The last deploy was **a9f4de8c**.', [[1_700_000_002_000, 1_700_000_004_000] as const]]]) })));
    for (let i = 0; i < 4; i++) await settle();
    const marked = [...host.querySelectorAll('.ca-thread-said.is-to-you')];
    // The reply, said while its turn ran, and not the same words at the end of the turn after.
    expect(marked.map((el) => el.textContent)).toEqual([expect.stringContaining('The last deploy was a9f4de8c.')]);
    expect([...host.querySelectorAll('.ca-thread-said.is-agent')].filter((el) => el.textContent?.includes('a9f4de8c')).length).toBe(2);
    // Another reply, one the conversation doesn't have, shows as it was.
    const other = [...host.querySelectorAll('.ca-thread-said.is-agent')].find((el) => el.textContent?.includes('Nothing since this morning.'));
    expect(other?.classList.contains('is-to-you')).toBe(false);
    act(() => root.unmount());
  });
});

describe('commands run in your terminal', () => {
  it('renders command, output, failure styling, and status note in .ca-thread-ran', async () => {
    engine.answer('session_page', () => ({
      items: [
        item(0, 'you', '! kubectl get pods', { id: 'ran:1:0:0', input: 'kubectl get pods', shell: true, cwd: '/Users/me/projects/app' }),
        item(0, 'result', '', { id: 'ran:1:0:0', n: 1, output: 'web-1 Running' }),
        item(10, 'you', '! npm test', { id: 'ran:2:10:0', input: 'npm test', shell: true, failed: true }),
        item(10, 'result', 'Exited with status 1 · Last 60 lines', { id: 'ran:2:10:0', n: 1, output: 'FAIL auth.test.ts', failed: true }),
        item(20, 'you', '! true', { id: 'ran:3:20:0', input: 'true', shell: true }),
        item(20, 'result', 'Printed nothing', { id: 'ran:3:20:0', n: 1 }),
      ],
      before: null,
      after: 30,
    }));
    engine.answer('session_newer', () => ({ items: [], before: null, after: 30 }));
    engine.answer('session_stream', () => null);
    const s = session({ key: 'claude:claude:ran-test', status: 'idle' });
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => root.render(createElement(SessionThread, { session: s, now: 1_700_000_500_000, onOpen: () => {}, fallback: null })));
    for (let i = 0; i < 4; i++) await settle();

    const blocks = [...host.querySelectorAll('.ca-thread-ran')];
    expect(blocks.length).toBe(3);

    // 1. Clean successful run: command + output, no status note, not failed.
    expect(blocks[0].querySelector('.ca-thread-in')?.textContent).toBe('! kubectl get pods');
    expect(blocks[0].querySelector('.ca-thread-out')?.textContent).toBe('web-1 Running');
    expect(blocks[0].querySelector('.ca-thread-out')?.classList.contains('is-failed')).toBe(false);
    expect(blocks[0].querySelector('.ca-thread-ranmeta')).toBeNull();

    // 2. Failed truncated run: output + status note both marked is-failed.
    expect(blocks[1].querySelector('.ca-thread-in')?.textContent).toBe('! npm test');
    expect(blocks[1].querySelector('.ca-thread-out')?.classList.contains('is-failed')).toBe(true);
    const failedMeta = blocks[1].querySelector('.ca-thread-ranmeta');
    expect(failedMeta?.textContent).toBe('Exited with status 1 · Last 60 lines');
    expect(failedMeta?.classList.contains('is-failed')).toBe(true);

    // 3. Empty output run: no output block, quiet non-failed status note.
    expect(blocks[2].querySelector('.ca-thread-in')?.textContent).toBe('! true');
    expect(blocks[2].querySelector('.ca-thread-out')).toBeNull();
    const emptyMeta = blocks[2].querySelector('.ca-thread-ranmeta');
    expect(emptyMeta?.textContent).toBe('Printed nothing');
    expect(emptyMeta?.classList.contains('is-failed')).toBe(false);

    act(() => root.unmount());
  });
});

describe('on-demand full tool output', () => {
  it('loads full output when a clipped tool call is expanded, caches it, and toggles height', async () => {
    const calls: Array<{ key: string; cursor: number; n: number }> = [];
    let resolveLoad!: (value: { output: string; clipped: boolean }) => void;
    engine.answer('session_page', () => ({
      items: [
        item(0, 'you', 'Check the transcript'),
        item(10, 'tool', 'Granola · get_meeting_transcript', { id: 'call-1', input: '{"meeting_id":"m1"}' }),
        item(20, 'result', '', { id: 'call-1', n: 2, output: '{"title":"Demo"}\n…\n"end"}', outputClipped: true }),
      ],
      before: null,
      after: 30,
    }));
    engine.answer('session_newer', () => ({ items: [], before: null, after: 30 }));
    engine.answer('session_stream', () => null);
    engine.answer('session_tool_output', (args: Record<string, unknown>) => {
      calls.push({ key: args.key as string, cursor: args.cursor as number, n: args.n as number });
      return new Promise((resolve) => {
        resolveLoad = resolve;
      });
    });

    const s = session({ key: 'claude:claude:clip-test', status: 'idle' });
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => root.render(createElement(SessionThread, { session: s, now: 1_700_000_500_000, onOpen: () => {}, fallback: null })));
    for (let i = 0; i < 4; i++) await settle();

    // Collapsed: nothing fetched yet.
    expect(calls.length).toBe(0);

    // Expand the tool call: preview shows immediately while loading full output.
    const head = host.querySelector<HTMLButtonElement>('.ca-thread-toolhead');
    expect(head).not.toBeNull();
    act(() => head!.click());
    await settle();

    expect(calls).toEqual([{ key: 'claude:claude:clip-test', cursor: 20, n: 2 }]);
    expect(host.querySelector('.ca-thread-out')?.textContent).toBe('{"title":"Demo"}\n…\n"end"}');
    expect(host.querySelector('.ca-thread-outmeta')?.textContent).toContain('Loading full output…');

    // Resolve full output: replaces preview, shows size and Expand height toggle.
    const fullText = `{"title":"Demo","transcript":"${'a'.repeat(4000)}END"}`;
    act(() => resolveLoad({ output: fullText, clipped: false }));
    for (let i = 0; i < 3; i++) await settle();

    expect(host.querySelector('.ca-thread-out')?.textContent).toBe(fullText);
    expect(host.querySelector('.ca-thread-outmeta')?.textContent).toContain('Full output');
    const toggle = [...host.querySelectorAll<HTMLButtonElement>('.ca-thread-outbtn')].find((b) => b.textContent === 'Expand height');
    expect(toggle).toBeDefined();
    act(() => toggle!.click());
    expect(host.querySelector('.ca-thread-out')?.classList.contains('is-tall')).toBe(true);
    expect(toggle!.textContent).toBe('Shorter');

    // Collapse and re-expand: served from per-thread cache without a second RPC.
    act(() => head!.click());
    await settle();
    act(() => head!.click());
    await settle();
    expect(calls.length).toBe(1);
    expect(host.querySelector('.ca-thread-out')?.textContent).toBe(fullText);

    act(() => root.unmount());
  });

  it('keeps the clipped preview and offers Retry if loading full output fails', async () => {
    let attempt = 0;
    engine.answer('session_page', () => ({
      items: [
        item(0, 'you', 'Run check'),
        item(10, 'tool', 'Bash · `cat big.json`', { id: 'call-err', input: 'cat big.json' }),
        item(20, 'result', '', { id: 'call-err', n: 0, output: 'head\n…\ntail', outputClipped: true }),
      ],
      before: null,
      after: 30,
    }));
    engine.answer('session_newer', () => ({ items: [], before: null, after: 30 }));
    engine.answer('session_stream', () => null);
    engine.answer('session_tool_output', () => {
      attempt += 1;
      if (attempt === 1) return Promise.reject(new Error('Device offline'));
      return { output: 'head\nmiddle\ntail', clipped: true };
    });

    const s = session({ key: 'claude:claude:clip-err', status: 'idle' });
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => root.render(createElement(SessionThread, { session: s, now: 1_700_000_500_000, onOpen: () => {}, fallback: null })));
    for (let i = 0; i < 4; i++) await settle();

    act(() => host.querySelector<HTMLButtonElement>('.ca-thread-toolhead')!.click());
    for (let i = 0; i < 4; i++) await settle();

    expect(host.querySelector('.ca-thread-out')?.textContent).toBe('head\n…\ntail');
    expect(host.querySelector('.ca-thread-outmeta')?.textContent).toContain('Couldn’t load full output: Device offline');
    const retry = [...host.querySelectorAll<HTMLButtonElement>('.ca-thread-outbtn')].find((b) => b.textContent === 'Retry');
    expect(retry).toBeDefined();

    act(() => retry!.click());
    for (let i = 0; i < 4; i++) await settle();
    expect(host.querySelector('.ca-thread-out')?.textContent).toBe('head\nmiddle\ntail');
    expect(host.querySelector('.ca-thread-outmeta')?.textContent).toContain('exceeds 1 MB');

    act(() => root.unmount());
  });

  it('loads clipped ! shell command output only when Show full output is clicked', async () => {
    let calls = 0;
    engine.answer('session_page', () => ({
      items: [
        item(0, 'you', '! cat log.txt', { id: 'ran:1:0:0', input: 'cat log.txt', shell: true }),
        item(0, 'result', '', { id: 'ran:1:0:0', n: 1, output: 'start\n…\nfinish', outputClipped: true }),
      ],
      before: null,
      after: 10,
    }));
    engine.answer('session_newer', () => ({ items: [], before: null, after: 10 }));
    engine.answer('session_stream', () => null);
    engine.answer('session_tool_output', () => {
      calls += 1;
      return { output: 'start\nall the middle lines\nfinish', clipped: false };
    });

    const s = session({ key: 'claude:claude:clip-bang', status: 'idle' });
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => root.render(createElement(SessionThread, { session: s, now: 1_700_000_500_000, onOpen: () => {}, fallback: null })));
    for (let i = 0; i < 4; i++) await settle();

    expect(calls).toBe(0);
    const btn = [...host.querySelectorAll<HTMLButtonElement>('.ca-thread-outbtn')].find((b) => b.textContent === 'Show full output');
    expect(btn).toBeDefined();

    act(() => btn!.click());
    for (let i = 0; i < 4; i++) await settle();
    expect(calls).toBe(1);
    expect(host.querySelector('.ca-thread-out')?.textContent).toBe('start\nall the middle lines\nfinish');

    act(() => root.unmount());
  });
});

describe('SessionThread live reply handing over to its record', () => {
  const key = 'claude:claude:live1';
  const frame = () => act(() => new Promise<void>((r) => requestAnimationFrame(() => r())));
  /** The agent's words on screen, in order, each with where it came from: the record, what was
   *  kept as it left the live reply, or what's being written. */
  const said = (host: HTMLElement) =>
    [...host.querySelectorAll('.ca-thread-said.is-agent, .ca-thread-tool')].map((el) => (el.classList.contains('ca-thread-tool') ? 'call' : (el.querySelector('.ca-thread-agent')?.textContent ?? '')));
  /** Reads of what's new, answered as the test says. */
  const reads = () => {
    const due: ((p: TranscriptPage) => void)[] = [];
    engine.answer('session_newer', () => new Promise<TranscriptPage>((r) => due.push(r)));
    return {
      answer: async (items: TranscriptItem[], after: number) => {
        due.shift()!({ items, before: null, after });
        await settle();
      },
      waiting: () => due.length,
    };
  };
  const mount = async (s: Session) => {
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    const show = (next: Session) => act(() => root.render(createElement(SessionThread, { session: next, now: 1_700_000_500_000, onOpen: () => {}, fallback: null })));
    show(s);
    for (let i = 0; i < 4; i++) await settle();
    return {
      host,
      show,
      done: () => {
        act(() => root.unmount());
        host.remove();
      },
    };
  };
  const stream = async (text: string | null) => {
    act(() => engine.emit('hosted-stream', text == null ? { key } : { key, text, tool: null }));
    await frame();
    await settle();
  };

  it('keeps a finished turn folded and a running turn open while a prompt is on its way', async () => {
    engine.answer('session_page', { items: [item(0, 'you', 'Check the config.'), item(1, 'agent', 'Reading it.'), item(2, 'agent', 'All good.')], before: null, after: 3 });
    engine.answer('session_stream', () => null);
    const newer = reads();
    const idle = session({ key, status: 'idle', live: true });
    const t = await mount(idle);
    await newer.answer([], 3);
    const fold = t.host.querySelector('.ca-thread-turnhead');
    expect(fold).not.toBeNull();

    const text = 'Check the docs too.';
    const send: Ahead = { id: 'follow-up', at: Date.now(), doneAt: null, shownAt: null, change: { kind: 'send', key, text, starts: true, working: false } };
    const steer: Ahead = { id: 'mid-turn', at: send.at + 5000, doneAt: null, shownAt: null, change: { kind: 'send', key, text: 'Include the guide.', starts: true, working: true } };
    try {
      act(() => engine.emit('ahead', { from: 'other', put: send }));
      t.show({ ...idle, status: 'working' });
      await settle();
      expect(t.host.querySelector('.ca-thread-said.is-ahead')?.textContent).toContain(text);
      expect(t.host.querySelector('.ca-thread-turnhead')).toBe(fold);
      await stream('On it.');
      expect(said(t.host)).toEqual(['All good.', 'On it.']);

      await newer.answer([{ ...item(3, 'you', text), at: send.at }, item(4, 'agent', 'On it.'), item(5, 'agent', 'Found a typo.')], 6);
      expect(t.host.querySelector('.ca-thread-said.is-ahead')).toBeNull();
      expect(t.host.querySelector('.ca-thread-turnhead')).toBe(fold);
      expect(said(t.host)).toEqual(['All good.', 'On it.', 'Found a typo.']);

      act(() => engine.emit('ahead', { from: 'other', put: steer }));
      await settle();
      expect(t.host.querySelector('.ca-thread-said.is-ahead')?.textContent).toContain('Include the guide.');
      expect(said(t.host)).toEqual(['All good.', 'On it.', 'Found a typo.']);
    } finally {
      act(() => engine.emit('ahead', { from: 'other', drop: steer.id }));
      act(() => engine.emit('ahead', { from: 'other', drop: send.id }));
      t.done();
    }
  });

  it('keeps a reply the next one takes the place of until the record’s copy is read, which it reads at once', async () => {
    engine.answer('session_page', () => ({ items: [item(0, 'you', 'Check the config.')], before: null, after: 10 }));
    engine.answer('session_stream', () => null);
    const newer = reads();
    const working = session({ key, status: 'working', live: true });
    const t = await mount(working);
    await newer.answer([], 10);

    await stream('Looking at the config.');
    expect(said(t.host)).toEqual(['Looking at the config.']);
    const asked = engine.sent('session_newer').length;
    // The record has it, and the stream goes on to the next message before a board says so.
    await stream('Now the hook.');
    expect(said(t.host)).toEqual(['Looking at the config.', 'Now the hook.']);
    expect(engine.sent('session_newer')).toHaveLength(asked + 1);

    await newer.answer([item(10, 'agent', 'Looking at the config.'), item(20, 'tool', 'Bash · ls', { id: 't1' })], 30);
    // The record's copy in its place, before its call, and only once.
    expect(said(t.host)).toEqual(['Looking at the config.', 'call', 'Now the hook.']);
    t.done();
  });

  it('keeps a reply its stream let go of before its record had it, through reads that come back without it', async () => {
    engine.answer('session_page', () => ({ items: [item(0, 'you', 'Check the config.')], before: null, after: 10 }));
    engine.answer('session_stream', () => null);
    const newer = reads();
    const t = await mount(session({ key, status: 'working', live: true, hosted: true }));
    await newer.answer([], 10);
    await stream('Looking at the config.');
    // A hosted session's stream lets it go at the next call, whether or not its record has it.
    await stream('');
    expect(newer.waiting()).toBe(1);
    await newer.answer([], 10);
    expect(said(t.host)).toEqual(['Looking at the config.']);

    t.show(session({ key, status: 'working', live: true, hosted: true, lastActivity: 1_700_000_400_000 }));
    await settle();
    await newer.answer([item(10, 'agent', 'Looking at the config.'), item(20, 'tool', 'Bash · ls', { id: 't1' })], 30);
    expect(said(t.host)).toEqual(['Looking at the config.', 'call']);
    t.done();
  });

  it('lets a kept reply go once its turn is over and the record read since hasn’t it', async () => {
    engine.answer('session_page', () => ({ items: [item(0, 'you', 'Check the config.')], before: null, after: 10 }));
    engine.answer('session_stream', () => null);
    const newer = reads();
    const t = await mount(session({ key, status: 'working', live: true, hosted: true }));
    await newer.answer([], 10);
    await stream('Looking at the config.');
    await stream('');
    await newer.answer([], 10);
    expect(said(t.host)).toEqual(['Looking at the config.']);

    // Stopped before the record had it: the turn's over, and the read that sets off doesn't have it.
    t.show(session({ key, status: 'idle', live: true, hosted: true, lastActivity: 1_700_000_400_000 }));
    await settle();
    expect(said(t.host)).toEqual(['Looking at the config.']);
    await newer.answer([], 10);
    expect(said(t.host)).toEqual([]);
    t.done();
  });

  it('doesn’t show a reply again once its record has it, though a call came after it', async () => {
    engine.answer('session_page', () => ({ items: [item(0, 'you', 'Check the config.')], before: null, after: 10 }));
    // Claude Code's stream goes once a read asks after the record has it: not yet.
    engine.answer('session_stream', () => ({ key, text: 'Looking at the config.', tool: null }));
    const newer = reads();
    const t = await mount(session({ key, status: 'working', live: true }));
    await newer.answer([], 10);
    await stream('Looking at the config.');
    t.show(session({ key, status: 'working', live: true, lastActivity: 1_700_000_400_000 }));
    await settle();
    await newer.answer([item(10, 'agent', 'Looking at the config.\n'), item(20, 'tool', 'Bash · ls', { id: 't1' })], 30);
    await frame();
    expect(said(t.host)).toEqual(['Looking at the config.', 'call']);
    t.done();
  });

  it('shows a reply once when its record has it with a prompt of yours after it', async () => {
    engine.answer('session_page', () => ({ items: [item(0, 'you', 'Check the config.')], before: null, after: 10 }));
    let streaming = true;
    engine.answer('session_stream', () => (streaming ? { key, text: 'Your first answers are in.', tool: null } : null));
    const newer = reads();
    // It waits on a question, which Claude Code writes to the record with what came before it only
    // once it's answered.
    const t = await mount(session({ key, status: 'needs', live: true }));
    await newer.answer([], 10);
    await frame();
    await settle();
    expect(said(t.host)).toEqual(['Your first answers are in.']);

    // Answered: the record has it, then your next prompt, and the stream lets it go.
    streaming = false;
    t.show(session({ key, status: 'working', live: true, lastActivity: 1_700_000_400_000 }));
    await settle();
    await newer.answer([item(10, 'agent', 'Your first answers are in.'), item(20, 'you', 'Go on.')], 30);
    await frame();
    await settle();
    expect(said(t.host)).toEqual(['Your first answers are in.']);
    t.done();
  });

  it('keeps the turn’s last reply as the turn ends until the read that sets off lands', async () => {
    engine.answer('session_page', () => ({ items: [item(0, 'you', 'Check the config.')], before: null, after: 10 }));
    engine.answer('session_stream', () => null);
    const newer = reads();
    const t = await mount(session({ key, status: 'working', live: true }));
    await newer.answer([], 10);
    await stream('All done: the config reads fine.');
    expect(said(t.host)).toEqual(['All done: the config reads fine.']);

    // The board says the turn ended, ahead of the read of the record it sets off.
    t.show(session({ key, status: 'idle', live: true, lastActivity: 1_700_000_400_000 }));
    await settle();
    expect(newer.waiting()).toBe(1);
    expect(said(t.host)).toEqual(['All done: the config reads fine.']);

    await newer.answer([item(10, 'agent', 'All done: the config reads fine.')], 20);
    expect(said(t.host)).toEqual(['All done: the config reads fine.']);
    expect(t.host.querySelector('.ca-thread-who')).toBeNull();
    t.done();
  });

  it('doesn’t take back what’s being written for an answer about it that comes after a later one', async () => {
    engine.answer('session_page', () => ({ items: [item(0, 'you', 'Check the config.')], before: null, after: 10 }));
    const streams: ((st: unknown) => void)[] = [];
    engine.answer('session_stream', () => new Promise((r) => streams.push(r)));
    const newer = reads();
    const t = await mount(session({ key, status: 'working', live: true }));
    await newer.answer([], 10);
    // As it opened, and after the first read.
    expect(streams).toHaveLength(2);
    streams.splice(0).forEach((r) => r(null));
    t.show(session({ key, status: 'working', live: true, lastActivity: 1_700_000_400_000 }));
    await settle();
    t.show(session({ key, status: 'working', live: true, lastActivity: 1_700_000_410_000 }));
    await settle();
    await newer.answer([], 10);
    await newer.answer([], 10);
    expect(streams).toHaveLength(2);
    // What the later read was told comes back first; the earlier answer, shorter, after it.
    act(() => streams[1]({ key, text: 'Looking at the config.', tool: null }));
    await frame();
    await settle();
    act(() => streams[0]({ key, text: 'Looking at', tool: null }));
    await frame();
    await settle();
    expect(said(t.host)).toEqual(['Looking at the config.']);
    t.done();
  });

  it('takes in each read of what’s new that lands, though the board asked again meanwhile, but not one a later read landed ahead of', async () => {
    engine.answer('session_page', () => ({ items: [item(0, 'you', 'Check the config.')], before: null, after: 10 }));
    engine.answer('session_stream', () => null);
    const due: ((p: TranscriptPage) => void)[] = [];
    engine.answer('session_newer', () => new Promise<TranscriptPage>((r) => due.push(r)));
    const answer = async (i: number, items: TranscriptItem[], after: number) => {
      due[i]({ items, before: null, after });
      await settle();
    };
    const t = await mount(session({ key, status: 'working', live: true }));
    // The session goes on while the first read is on its way: the next is asked at once, so a
    // read that hangs holds nothing up.
    t.show(session({ key, status: 'working', live: true, lastActivity: 1_700_000_400_000 }));
    await settle();
    expect(engine.sent('session_newer').map((a) => a.after)).toEqual([10, 10]);

    await answer(0, [item(10, 'agent', 'Halfway there.')], 20);
    expect(said(t.host)).toEqual(['Halfway there.']);
    await answer(1, [item(10, 'agent', 'Halfway there.'), item(20, 'agent', 'Done.')], 30);
    expect(said(t.host)).toEqual(['Halfway there.', 'Done.']);

    // Two more: the later one lands first, and the earlier, with less, after it.
    t.show(session({ key, status: 'working', live: true, lastActivity: 1_700_000_410_000 }));
    await settle();
    t.show(session({ key, status: 'working', live: true, lastActivity: 1_700_000_420_000 }));
    await settle();
    expect(engine.sent('session_newer').map((a) => a.after)).toEqual([10, 10, 30, 30]);
    await answer(3, [item(30, 'tool', 'Bash · ls', { id: 't1' }), item(40, 'agent', 'All checked.')], 50);
    await answer(2, [item(30, 'tool', 'Bash · ls', { id: 't1' })], 40);
    expect(said(t.host)).toEqual(['Halfway there.', 'Done.', 'call', 'All checked.']);
    t.done();
  });
});
