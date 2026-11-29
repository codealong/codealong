// Prefs persistence codec and context-menu builders for the Working Set Map (WorkingSetCanvas.tsx).

import { takesAll, type BoardDoc } from '../boards/model';
import type { MenuSpec } from '../contextMenu';
import { cleanMapState, refId, type MapLayoutState, type RefItem } from '../canvas/model';
import { resolveSelectionBatch, type SelectionBatch } from '../canvas/selection';
import {
  detachNode,
  groupManyNodes,
  pullInNode,
  type WorkingCluster,
  type WorkingNode,
  type WorkingSetGraph,
  type WorkingSetPrefs,
} from '../canvas/workingSet';
import type { Codec } from '../stored';

export const PREFS_BY_PROJECT: Codec<Record<string, WorkingSetPrefs>> = {
  parse: (raw) => {
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return undefined;
    const out: Record<string, WorkingSetPrefs> = {};
    for (const [k, v] of Object.entries(parsed)) {
      if (!v || typeof v !== 'object') continue;
      const p = v as Partial<WorkingSetPrefs>;
      out[k] = {
        pinnedPos: p.pinnedPos && typeof p.pinnedPos === 'object' ? p.pinnedPos : {},
        shelved: Array.isArray(p.shelved) ? p.shelved.filter((x): x is string => typeof x === 'string') : [],
        pinnedIn: Array.isArray(p.pinnedIn) ? p.pinnedIn.filter((x): x is string => typeof x === 'string') : [],
        groups: p.groups && typeof p.groups === 'object' ? p.groups : {},
        groupNames: p.groupNames && typeof p.groupNames === 'object' ? p.groupNames : {},
      };
    }
    return out;
  },
  format: (value) => JSON.stringify(value),
};

export const EMPTY_MAP: Record<string, WorkingSetPrefs> = {};

export function mapToPrefs(map: MapLayoutState | undefined): WorkingSetPrefs {
  return {
    pinnedPos: map?.pinnedPos ?? {},
    groups: map?.groups ?? {},
    groupNames: map?.groupNames ?? {},
    shelved: map?.shelvedHubs ?? [],
    pinnedIn: [],
  };
}

export function prefsToMap(p: WorkingSetPrefs): MapLayoutState | undefined {
  return cleanMapState({
    pinnedPos: p.pinnedPos,
    groups: p.groups,
    groupNames: p.groupNames,
    shelvedHubs: p.shelved.filter((id) => id.startsWith('schedule:')),
  });
}

export interface NodeMenuInput {
  node: WorkingNode;
  selection: ReadonlySet<string>;
  graph: WorkingSetGraph;
  prefs: WorkingSetPrefs;
  clusterOfNode: Map<string, WorkingCluster>;
  refOf: (id: string) => RefItem | null;
  menuFor: (it: RefItem) => MenuSpec;
  multiMenuFor?: (batch: Exclude<SelectionBatch, null | { kind: 'one'; item: RefItem }>) => MenuSpec;
  onShowSchedule?: (id: string) => void;
  updatePrefs: (fn: (cur: WorkingSetPrefs) => WorkingSetPrefs) => void;
  onShelveMany: (ids: string[]) => void;
  onUndo: (message: string, undo: () => void, icon?: string) => void;
}

/** Context menu for one node or a multi-selected set of nodes on the Map. */
export function nodeMenuSpec(input: NodeMenuInput): MenuSpec {
  const { node, selection, graph, prefs, clusterOfNode, refOf, menuFor, multiMenuFor, onShowSchedule, updatePrefs, onShelveMany, onUndo } = input;
  if (selection.has(node.id) && selection.size > 1) {
    const ids = [...selection];
    const batch = resolveSelectionBatch(selection, refOf);
    const batchItems = batch && batch.kind !== 'one' && multiMenuFor ? multiMenuFor(batch) : [];
    const clustersHit = new Set(ids.map((id) => clusterOfNode.get(id)?.id ?? id));
    const mapItems: MenuSpec = [
      ...(clustersHit.size > 1
        ? [
            {
              label: `Group ${ids.length} into one cluster`,
              run: () => {
                const before = prefs;
                const anchor = ids[0];
                updatePrefs((p) => groupManyNodes(p, ids.slice(1), anchor, clusterOfNode.get(anchor)?.id));
                onUndo(`Grouped ${ids.length} items into one cluster`, () => updatePrefs(() => before), 'subtask');
              },
            },
          ]
        : []),
      { label: `Remove ${ids.length} from board`, run: () => onShelveMany(ids) },
    ];
    return batchItems.length > 0 ? [...batchItems, 'separator', ...mapItems] : mapItems;
  }

  const extra: MenuSpec = [
    { label: 'Remove from board', run: () => onShelveMany([node.id]) },
    ...(clusterOfNode.has(node.id)
      ? [
          {
            label: 'Detach from cluster',
            run: () => {
              const b = graph.boxes.get(node.id);
              if (b) updatePrefs((p) => detachNode(p, node.id, { x: b.x + 60, y: b.y + 40 }));
            },
          },
        ]
      : []),
    ...(prefs.pinnedPos[node.id]
      ? [
          {
            label: 'Unpin position',
            run: () =>
              updatePrefs((p) => {
                const pinnedPos = { ...p.pinnedPos };
                delete pinnedPos[node.id];
                return { ...p, pinnedPos };
              }),
          },
        ]
      : []),
  ];
  if (node.kind === 'session') {
    const base = menuFor({ kind: 'ref', ref: 'session', key: node.key, x: 0, y: 0, title: node.session.title });
    return [...base, 'separator', ...extra];
  }
  return [...(onShowSchedule ? [{ label: 'Open in Schedules', run: () => onShowSchedule(node.schedule.id) }] : []), ...extra];
}

export interface PullInMenuInput {
  board: BoardDoc | null;
  graph: WorkingSetGraph;
  prefs: WorkingSetPrefs;
  onPutOn?: (cards: string[]) => void;
  updatePrefs: (fn: (cur: WorkingSetPrefs) => WorkingSetPrefs) => void;
}

/** Pull-in menu listing shelved/quiet sessions and hidden schedule hubs. */
export function pullInMenuSpec({ board, graph, prefs, onPutOn, updatePrefs }: PullInMenuInput): MenuSpec {
  const items: MenuSpec = [];
  const noop = () => {};
  const addSession = (id: string) => {
    if (board && onPutOn) onPutOn([id]);
    else updatePrefs((cur) => pullInNode(cur, id));
  };
  const shelvedHubs = prefs.shelved.filter((id) => id.startsWith('schedule:'));
  if (graph.folded.shelvedSessions.length > 0) {
    items.push({ label: `Shelved (${graph.folded.shelvedSessions.length})`, run: noop, enabled: false });
    for (const p of graph.folded.shelvedSessions.slice(0, 10)) {
      const id = refId('session', p.session.key);
      items.push({ label: p.session.title, run: () => addSession(id) });
    }
    items.push({
      label: 'Restore all shelved',
      run: () => {
        if (board && onPutOn) onPutOn(graph.folded.shelvedSessions.map((p) => refId('session', p.session.key)));
        else updatePrefs((cur) => ({ ...cur, shelved: cur.shelved.filter((id) => id.startsWith('schedule:')) }));
      },
    });
  }
  if (shelvedHubs.length > 0) {
    if (items.length > 0) items.push('separator');
    items.push({
      label: `Restore hidden schedules (${shelvedHubs.length})`,
      run: () => updatePrefs((cur) => ({ ...cur, shelved: cur.shelved.filter((id) => !id.startsWith('schedule:')) })),
    });
  }
  if (graph.folded.quietSessions.length > 0) {
    if (items.length > 0) items.push('separator');
    const heading = board && !takesAll(board.rule) ? `Other sessions (${graph.folded.quietSessions.length})` : `Recent quiet sessions (${graph.folded.quietSessions.length})`;
    items.push({ label: heading, run: noop, enabled: false });
    for (const p of graph.folded.quietSessions.slice(0, 14)) {
      const id = refId('session', p.session.key);
      items.push({ label: p.session.title, run: () => addSession(id) });
    }
  }
  if (items.length === 0) items.push({ label: 'All sessions are already on this map', run: noop, enabled: false });
  return items;
}
