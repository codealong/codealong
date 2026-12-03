// What a card on the canvas does in the main window (App.tsx, ui/CanvasView.tsx), from what a
// render of the window has: opened where its thing lives, as a double-click on its row would, and
// its right-click menu, which is the one its row has in the other views.

import { openUrl } from '../api';
import { sessionItemOf, type ListRow } from '../boardLists';
import type { MenuSpec } from '../contextMenu';
import type { LaneItem } from '../lanes';
import type { TodoItem } from '../todos';
import type { Lane, PrItem, Session, Todo } from '../types';
import type { PrRowItem } from '../ui/PrsView';
import type { SessionItem } from '../ui/SessionsView';
import type { Entities, RefItem } from './model';
import type { SelectionMultiBatch } from './selection';

/** What the window has for them, as one render has it. */
export interface CardsHas {
  /** What the canvas can show, and every todo of the board's project as the Todo view rows them. */
  canvasEntities: Entities;
  /** Archived sessions in the board's scope (hydrated or legacy inline) for saved Canvas cards. */
  archivedByKey?: ReadonlyMap<string, { lane: Lane; session: Session }>;
  /** On-demand lookup for saved archived session cards not yet hydrated (e.g. first right-click or fast double-click while Archived is folded). */
  resolveArchived?: (keys: string[]) => Promise<ReadonlyMap<string, { lane: Lane; session: Session }>>;
  todoItems: readonly TodoItem[];
  /** Opens one of a worktree's targets where it lives; and a row, as a double-click on it does. */
  open: (lane: Lane | null, targetId: string | null | undefined) => void;
  openRow: (row: ListRow | null) => void;
  setToast: (message: string) => void;
  /** The menus the rows have in the other views. */
  laneMenuSpec: (lane: Lane) => MenuSpec;
  sessionMenuSpec: (lane: Lane, s: Session, pin: 'session' | 'worktree') => MenuSpec;
  todoMenuSpec: (r: TodoItem) => MenuSpec;
  prMenuSpec: (r: PrRowItem) => MenuSpec;
  prRowOf: (pr: PrItem) => PrRowItem;
  /** Batch right-click menu builders shared with the list views. */
  sessionsMenuSpec?: (rows: SessionItem[]) => MenuSpec;
  lanesMenuSpec?: (rows: LaneItem[]) => MenuSpec;
  prsMenuSpec?: (rows: PrRowItem[]) => MenuSpec;
  todosMenuSpec?: (rows: TodoItem[]) => MenuSpec;
  /** Shows a todo in the Todo view. */
  showTodo: (t: Todo) => void;
}

export function cardActsOf(has: CardsHas): {
  openCard: (it: RefItem) => void;
  cardMenu: (it: RefItem) => MenuSpec;
  multiCardMenu: (batch: SelectionMultiBatch) => MenuSpec;
  resolveCardMenu: (it: RefItem) => MenuSpec | Promise<MenuSpec>;
  resolveMultiCardMenu: (batch: SelectionMultiBatch) => MenuSpec | Promise<MenuSpec>;
} {
  const sessionOf = (key: string) => has.canvasEntities.sessions.get(key) ?? has.archivedByKey?.get(key);

  /** Opens a card on the canvas where it lives, as a double-click on its row would. */
  const openCard = (it: RefItem) => {
    const e = has.canvasEntities;
    if (it.ref === 'worktree') {
      const lane = e.lanes.get(it.key);
      if (lane) has.open(lane, lane.defaultTarget);
    } else if (it.ref === 'session') {
      const p = sessionOf(it.key);
      if (p) {
        has.open(p.lane, p.session.openTarget);
      } else if (has.resolveArchived) {
        void has
          .resolveArchived([it.key])
          .then((resolved) => {
            const found = resolved.get(it.key);
            if (found) has.open(found.lane, found.session.openTarget);
          })
          .catch((err: unknown) => has.setToast(String(err)));
      }
    } else if (it.ref === 'todo') {
      has.openRow(has.todoItems.find((r) => r.todo.id === it.key) ?? null);
    } else {
      const pr = e.prs.get(it.key);
      if (pr) openUrl(pr.url).catch((err: unknown) => has.setToast(String(err)));
    }
  };

  /** A card's right-click menu: the one its row has in the other views. */
  const cardMenu = (it: RefItem): MenuSpec => {
    const e = has.canvasEntities;
    if (it.ref === 'worktree') {
      const lane = e.lanes.get(it.key);
      return lane ? has.laneMenuSpec(lane) : [];
    }
    if (it.ref === 'session') {
      const p = sessionOf(it.key);
      return p ? has.sessionMenuSpec(p.lane, p.session, 'session') : [];
    }
    if (it.ref === 'todo') {
      const r = has.todoItems.find((x) => x.todo.id === it.key);
      return r ? [...has.todoMenuSpec(r), 'separator', { label: 'Show in Todo', run: () => has.showTodo(r.todo) }] : [];
    }
    const pr = e.prs.get(it.key);
    return pr ? has.prMenuSpec(has.prRowOf(pr)) : [];
  };

  /** Batch right-click menu for several selected cards of the same kind on Map or Canvas. */
  const multiCardMenu = (batch: SelectionMultiBatch): MenuSpec => {
    const e = has.canvasEntities;
    switch (batch.kind) {
      case 'sessions': {
        const rows = batch.keys.flatMap((k) => {
          const p = sessionOf(k);
          return p ? [sessionItemOf(p)] : [];
        });
        return rows.length > 1 && has.sessionsMenuSpec ? has.sessionsMenuSpec(rows) : [];
      }
      case 'todos': {
        const rows = batch.keys.flatMap((k) => {
          const t = has.todoItems.find((r) => r.todo.id === k);
          return t ? [t] : [];
        });
        return rows.length > 1 && has.todosMenuSpec ? has.todosMenuSpec(rows) : [];
      }
      case 'worktrees': {
        const rows: LaneItem[] = batch.keys.flatMap((k) => {
          const lane = e.lanes.get(k);
          return lane ? [{ kind: 'lane' as const, key: lane.id, lane }] : [];
        });
        return rows.length > 1 && has.lanesMenuSpec ? has.lanesMenuSpec(rows) : [];
      }
      case 'prs': {
        const rows = batch.keys.flatMap((k) => {
          const pr = e.prs.get(k);
          return pr ? [has.prRowOf(pr)] : [];
        });
        return rows.length > 1 && has.prsMenuSpec ? has.prsMenuSpec(rows) : [];
      }
    }
  };
  /** Resolves an unhydrated saved archived session card on demand before building its context menu. */
  const resolveCardMenu = (it: RefItem): MenuSpec | Promise<MenuSpec> => {
    if (it.ref === 'session' && !sessionOf(it.key) && has.resolveArchived) {
      return has
        .resolveArchived([it.key])
        .then((resolved) => {
          const p = resolved.get(it.key);
          return p ? has.sessionMenuSpec(p.lane, p.session, 'session') : [];
        })
        .catch((err: unknown) => {
          has.setToast(String(err));
          return [];
        });
    }
    return cardMenu(it);
  };

  /** Resolves any unhydrated saved archived sessions in a multi-card selection before building its batch menu. */
  const resolveMultiCardMenu = (batch: SelectionMultiBatch): MenuSpec | Promise<MenuSpec> => {
    if (batch.kind === 'sessions' && has.sessionsMenuSpec && has.resolveArchived) {
      const missing = batch.keys.filter((k) => !sessionOf(k));
      if (missing.length > 0) {
        return has
          .resolveArchived(missing)
          .then((resolved) => {
            const rows = batch.keys.flatMap((k) => {
              const p = sessionOf(k) ?? resolved.get(k);
              return p ? [sessionItemOf(p)] : [];
            });
            return rows.length > 1 && has.sessionsMenuSpec ? has.sessionsMenuSpec(rows) : [];
          })
          .catch((err: unknown) => {
            has.setToast(String(err));
            return multiCardMenu(batch);
          });
      }
    }
    return multiCardMenu(batch);
  };

  return { openCard, cardMenu, multiCardMenu, resolveCardMenu, resolveMultiCardMenu };
}
