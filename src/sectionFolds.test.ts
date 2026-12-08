import { describe, expect, it } from 'vitest';
import { activeSessionRows, groupOfRow, hasSessionSections, isSectionFolded, PERSISTED_SECTION_FOLDS, sectionOfRow, toggleFoldList, unfoldList, visibleSessionRows, type SessionSectionParts } from './sectionFolds';
import { lane as makeLane, NOW, session as makeSession } from './testing/fixtures';
import { groupSessions, sessionSections, type SessionItem } from './ui/SessionsView';

function item(id: string, over: Parameters<typeof makeSession>[0] = {}, laneId = 'lane-1'): SessionItem {
  const lane = makeLane({ id: laneId, callsign: laneId });
  const session = makeSession({ key: id, title: id, lastActivity: NOW - 60_000, statusSince: NOW - 60_000, ...over });
  return { kind: 'agent', key: `${lane.id}::${session.key}`, lane, session };
}

describe('sectionFolds', () => {
  it('folds active sections only when not searching, never folds day dividers, and opens Archived for a search', () => {
    const folded = new Set(['working', 'pinned', 'today', 'yesterday', 'week', 'older']);
    expect(isSectionFolded('working', folded, false, false)).toBe(true);
    expect(isSectionFolded('working', folded, false, true)).toBe(false);
    expect(isSectionFolded('needs', folded, false, false)).toBe(false);
    for (const day of ['today', 'yesterday', 'week', 'older']) {
      expect(isSectionFolded(day, folded, false, false)).toBe(false);
    }
    // Archived starts folded; a search opens it on what it finds done this week (boardLists.ts
    // `archivedListed` says which), and showArchived on all of it.
    expect(isSectionFolded('archived', folded, false, false)).toBe(true);
    expect(isSectionFolded('archived', folded, false, true)).toBe(false);
    expect(isSectionFolded('archived', folded, true, false)).toBe(false);
  });

  it('persists only ambient sections, never urgent bays or day dividers', () => {
    for (const id of ['orchestrators', 'pinned', 'working', 'snoozed', 'idle']) {
      expect(PERSISTED_SECTION_FOLDS.has(id)).toBe(true);
    }
    for (const id of ['needs', 'unread', 'listening', 'today', 'yesterday', 'week', 'older', 'archived']) {
      expect(PERSISTED_SECTION_FOLDS.has(id)).toBe(false);
    }
  });

  it('toggles and unfolds lists without duplicates, keeping the same array when absent', () => {
    expect(toggleFoldList([], 'working')).toEqual(['working']);
    expect(toggleFoldList(['working', 'snoozed'], 'working')).toEqual(['snoozed']);
    expect(unfoldList(['working', 'snoozed'], 'working')).toEqual(['snoozed']);
    const kept = ['snoozed'];
    expect(unfoldList(kept, 'working')).toBe(kept);
  });

  it('omits rows from folded sections in visibleSessionRows while keeping hasSessionSections true', () => {
    const orch = item('orch', { orchestrator: { schedule: 's1' }, status: 'idle' });
    const pin = item('pin', { status: 'idle' });
    const pinHelper = item('pin-h', { status: 'working', helper: { parent: 'pin' } });
    const needs = item('needs', { status: 'needs' });
    const work = item('work', { status: 'working' });
    const arch = item('arch', { archived: true, status: 'idle' });

    const sections = sessionSections([needs, work], 'status', NOW);
    const parts: SessionSectionParts = {
      orchestrators: [orch],
      listening: [],
      pinned: [pin],
      topHelpers: new Map([['pin', [pinHelper]]]),
      sections,
      groups: null,
      archived: [arch],
    };

    const allOpen = visibleSessionRows(parts, (id) => id === 'archived');
    expect(allOpen.map((r) => r.key)).toEqual([orch.key, pin.key, pinHelper.key, needs.key, work.key]);

    const folded = new Set(['orchestrators', 'pinned', 'working']);
    const someFolded = visibleSessionRows(parts, (id) => isSectionFolded(id, folded, false, false));
    expect(someFolded.map((r) => r.key)).toEqual([needs.key]);

    // activeSessionRows keeps all active sessions regardless of folds, excluding archived.
    expect(activeSessionRows(parts).map((r) => r.key)).toEqual([orch.key, pin.key, pinHelper.key, needs.key, work.key]);

    // Folding every active section leaves no visible rows, yet still reports sections exist.
    const allFolded = visibleSessionRows(parts, () => true);
    expect(allFolded).toEqual([]);
    expect(hasSessionSections(parts, false)).toBe(true);

    // Opening archived adds archived rows at the end.
    const withArchived = visibleSessionRows(parts, (id) => isSectionFolded(id, folded, true, false));
    expect(withArchived.map((r) => r.key)).toEqual([needs.key, arch.key]);
  });

  it('skips children of collapsed groups in visibleSessionRows while keeping worktree headings selectable', () => {
    const work = item('work', { status: 'working' }, 'lane-a');
    const needs = item('needs', { status: 'needs' }, 'lane-b');
    const sections = sessionSections([needs, work], 'status', NOW);
    const groups = groupSessions(sections, 'worktree', { opened: new Set(), whole: false });
    const parts: SessionSectionParts = {
      orchestrators: [],
      listening: [],
      pinned: [],
      topHelpers: new Map(),
      sections,
      groups,
      archived: [],
    };

    // Alphabetical default: lane-a before lane-b regardless of status.
    expect(visibleSessionRows(parts, () => false).map((r) => r.key)).toEqual(['lane-a', work.key, 'lane-b', needs.key]);
    // Collapsing lane-a keeps its worktree heading selectable and skips its child session.
    expect(visibleSessionRows(parts, () => false, (g) => g.key === 'lane-a').map((r) => r.key)).toEqual(['lane-a', 'lane-b', needs.key]);
    // activeSessionRows still keeps all active sessions regardless of collapsed groups.
    expect(activeSessionRows(parts).map((r) => r.key)).toEqual([work.key, needs.key]);
  });

  it('finds the section or group of any row, both flat and grouped', () => {
    const orch = item('orch', { orchestrator: { schedule: 's1' }, status: 'idle' });
    const pin = item('pin', { status: 'idle' });
    const needs = item('needs', { status: 'needs' }, 'lane-a');
    const work = item('work', { status: 'working' }, 'lane-b');
    const arch = item('arch', { archived: true, status: 'idle' });
    const sections = sessionSections([needs, work], 'status', NOW);

    const flat: SessionSectionParts = {
      orchestrators: [orch],
      listening: [],
      pinned: [pin],
      topHelpers: new Map(),
      sections,
      groups: null,
      archived: [arch],
    };
    expect(sectionOfRow(orch.key, flat)).toBe('orchestrators');
    expect(sectionOfRow(pin.key, flat)).toBe('pinned');
    expect(sectionOfRow(needs.key, flat)).toBe('needs');
    expect(sectionOfRow(work.key, flat)).toBe('working');
    expect(sectionOfRow(arch.key, flat)).toBe('archived');
    expect(sectionOfRow('missing', flat)).toBeNull();

    const groups = groupSessions(sections, 'worktree', { opened: new Set(), whole: false });
    const grouped: SessionSectionParts = { ...flat, groups };
    expect(sectionOfRow(needs.key, grouped)).toBeNull();
    expect(sectionOfRow('lane-a', grouped)).toBeNull();
    expect(groupOfRow(needs.key, groups)?.key).toBe('lane-a');
    expect(groupOfRow('lane-a', groups)?.key).toBe('lane-a');
    expect(groupOfRow(work.key, groups)?.key).toBe('lane-b');
    expect(groupOfRow('missing', groups)).toBeNull();
  });
});
