// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { createRoot } from 'react-dom/client';
import { act } from '../../testing/dom';
import * as fx from '../../testing/fixtures';
import { summaryOf } from '../../canvas/workingSet';
import type { Session } from '../../types';
import { WorkingSetClusterPanel } from '../WorkingSetClusterPanel';
import { CardFace } from './CardFace';

describe('CardFace detail presets', () => {
  it('renders compact (Canvas), standard (Kanban) and rich (Map) from the same component', () => {
    const el = document.body.appendChild(document.createElement('div'));
    const root = createRoot(el);

    const session = fx.session({
      key: 'claude:northwind:atlas1',
      title: 'Fix webhook retry backoff',
      status: 'needs',
      need: 'approval',
      account: 'northwind',
      detail: 'Approve bash command',
    });
    const lane = fx.lane({ id: '/r/northwind/api', repo: 'northwind-api', callsign: 'api', sessions: [session] });
    const item = { ref: 'session' as const, key: session.key, title: session.title };
    const data = { ref: 'session' as const, lane, session };
    const onShelve = vi.fn();

    act(() =>
      root.render(
        <>
          <CardFace item={item} data={data} now={fx.NOW} detail="compact" />
          <CardFace item={item} data={data} now={fx.NOW} detail="standard" />
          <CardFace
            item={item}
            data={data}
            now={fx.NOW}
            detail="rich"
            meta={{
              action: { tier: 'urgent', label: 'Approve', deadline: 'due Fri' },
              summary: 'Waiting for approval to run migration.',
              scheduleName: 'Nightly watch',
              pinned: true,
              timers: [{ scheduleId: 'sc-1', name: 'Follow-up', words: 'in 30m' }],
              helpers: [{ session: fx.session({ key: 'claude:northwind:helper1', title: 'Helper' }) }],
              onShelve,
            }}
          />
        </>,
      ),
    );

    const cards = el.querySelectorAll('.ca-cv-card.is-session');
    expect(cards.length).toBe(3);

    // Compact (Canvas): 2-line face, no is-kanban or is-rich
    expect(cards[0].classList.contains('is-kanban')).toBe(false);
    expect(cards[0].classList.contains('is-rich')).toBe(false);
    expect(cards[0].querySelector('.ca-cv-l1')).toBeTruthy();
    expect(cards[0].querySelector('.ca-cv-l2')).toBeTruthy();

    // Standard (Kanban): is-kanban preset on the same CardFace root
    expect(cards[1].classList.contains('is-kanban')).toBe(true);
    expect(cards[1].classList.contains('is-rich')).toBe(false);

    // Rich (Map): action beacon, deadline, summary, repo/timer/helper footer, account last, shelve button
    expect(cards[2].classList.contains('is-rich')).toBe(true);
    expect(cards[2].classList.contains('tier-urgent')).toBe(true);
    expect(cards[2].querySelector('.ca-cv-beacon.tier-urgent')?.textContent).toBe('Approve');
    expect(cards[2].querySelector('.ca-cv-deadline')?.textContent).toBe('due Fri');
    expect(cards[2].querySelector('.ca-cv-summary')?.textContent).toBe('Waiting for approval to run migration.');
    expect(cards[2].querySelector('.ca-cv-foot .ca-cv-chip')?.textContent).toBe('northwind-api');
    expect(cards[2].querySelector('.ca-cv-foot .ca-cv-timer')?.textContent).toContain('in 30m');
    expect(cards[2].querySelector('.ca-cv-foot')?.lastElementChild?.textContent).toBe('northwind');

    const shelve = cards[2].querySelector<HTMLButtonElement>('.ca-cv-shelve');
    act(() => shelve?.click());
    expect(onShelve).toHaveBeenCalledTimes(1);

    act(() => root.unmount());
    el.remove();
  });
});

/** A session's line where the Map shows it: on its card, and in its cluster's overview. */
function onTheMap(fields: Partial<Session>): HTMLElement[] {
  const session = fx.session({ key: 'claude:northwind:map1', title: 'Map the canvas', ...fields });
  const lane = fx.lane({ id: '/r/northwind/app', repo: 'northwind-app', callsign: 'app', sessions: [session] });
  const action = { tier: 'quiet' as const, label: 'Idle', rank: 4 };
  const summary = summaryOf(session, fx.NOW);
  const node = { kind: 'session' as const, id: 'session:map1', key: session.key, session, lane, action, summary, timers: [], helpers: [], prs: [], pinned: false };
  const cluster = { id: 'c', title: 'Canvas', color: 'gray' as const, nodeIds: [node.id], x: 0, y: 0, w: 0, h: 0, urgentCount: 0, actionCount: 0, workingCount: 0, custom: false };
  const el = document.createElement('div');
  const root = createRoot(el);
  act(() =>
    root.render(
      <>
        <CardFace item={{ ref: 'session', key: session.key, title: session.title }} data={{ ref: 'session', lane, session }} now={fx.NOW} detail="rich" meta={{ action, summary }} />
        <WorkingSetClusterPanel cluster={cluster} nodes={[node]} now={fx.NOW} onSelectSession={vi.fn()} onOpenSession={vi.fn()} onShelve={vi.fn()} onRename={vi.fn()} onClose={vi.fn()} />
      </>,
    ),
  );
  const drawn = [el.querySelector<HTMLElement>('.ca-cv-summary')!, el.querySelector<HTMLElement>('.ca-ws-panel-row-note')!].map((line) => line.cloneNode(true) as HTMLElement);
  act(() => root.unmount());
  return drawn;
}

describe('a session’s line on the Map', () => {
  it('has its command as code, without the backticks', () => {
    for (const line of onTheMap({ status: 'needs', need: 'approval', detail: 'Bash · `git push origin canvas-minimap`' })) {
      expect(line.textContent).toBe('Bash · git push origin canvas-minimap');
      expect(line.querySelector('code.ca-ic')?.textContent).toBe('git push origin canvas-minimap');
    }
  });

  it('says when, where the engine left a time to fill in', () => {
    for (const line of onTheMap({ status: 'idle', detail: `last turn {ago:${fx.NOW - 3_600_000}}` })) {
      expect(line.textContent).toBe('last turn 1h ago');
    }
    for (const line of onTheMap({ status: 'needs', need: 'stuck', detail: `Stuck on \`cargo build\` for {for:${fx.NOW - 12 * 60_000}}` })) {
      expect(line.textContent).toBe('Stuck on cargo build for 12m');
    }
  });
});
