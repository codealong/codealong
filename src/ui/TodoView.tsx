// The Todo view: work you mean to hand an agent. In progress, In review, Ready and Waiting come
// in your order (drag, or ⌃⌘↑ ⌃⌘↓, to reorder), then Done under a fold, and Archived under
// another, the latest archived first and never grouped. In review holds the
// todos marked as ready for review and the ones whose PR is with its reviewers. A todo dragged out of the window
// is pinned to the desktop (useRowDrag.tsx). Waiting holds the todos marked as
// waiting and the ones not started that wait on a todo that isn't done. A row shows when the todo
// is due, its labels, what it waits on, the sessions on it with their status, and the worktree
// it's in.
// Type in the box at the top and press Return to add one. ⌘-click and ⇧-click pick several, to
// start in one session. The bar over the list sorts the todos that aren't done by status, in
// your order, or the newest added first (`TODO_SORTS`), puts each on one line or two
// (`TODO_ROWS`), and groups them under their status headings, as it starts, under their
// projects, worktrees or repos (groups.ts, Groups.tsx; a todo's worktree is the one its actions
// use, `TodoItem.lane`), or under none (`TODO_GROUPS`): grouped by place they keep your order but
// aren't reordered, Done is grouped among itself, and the ones with no worktree go under a heading
// of their own. Only under the status headings, sorted by status, are they reordered.

import { forwardRef, useContext, useEffect, useRef, type ReactNode } from 'react';
import { absolute, ago, middleTruncate } from '../format';
import { groupOptions, groupsOf, noneLabel, placeIn, type Grouped, type Place, type PlaceBy } from '../groups';
import { selectHow, type SelectHow } from '../picks';
import { todoRowLanes, todoRowSessions } from '../rowSignal';
import { attachmentsIn, blockedBy, itemSection, SECTION_WORD, statusSection, todoPr, type TodoItem, type TodoSection, type TodoSectionId, type TodoSort } from '../todos';
import type { Label, Lane, Pr, Session, Todo, TodoHint } from '../types';
import { Chip, cx, HarnessChip, Icon, Kbd, MoreChip, PrChip, ReorderHint, Row, SectionHeader, WorktreeChip } from './primitives';
import { rowsOptions, type RowLines } from './ListBar';
import { ProjectSaidHere, ProjectShown, ProjectTag } from './ProjectSaid';
import { GroupBlock, useGroupDrag, type GroupActs } from './Groups';
import { DueChip, LabelChip, TodoGlyph } from './TodoBits';
import { descriptionLine } from './DescriptionEditor';
import { useRowDrag, type DragProps } from './useRowDrag';
import { cmd } from '../platform';
import { todoSays } from '../rowEnds';
import { TodoEnd } from './TodoEnd';

/** How much each todo's row says: when it's due, its labels, sessions, worktree and PR on a second
 *  line, or one line with them at the end, as many as fit. */
/** Group by's buttons over Todo (groups.ts). */
export const TODO_GROUPS = groupOptions('todos', 'In progress, In review, Ready and Waiting');

/** What the heading over todos in no worktree says. */
export const TODO_NONE = 'No worktree';

/** Where a todo goes, grouped: its project, its worktree's repo, or its worktree. */
export function todoPlace(r: TodoItem, by: PlaceBy): Place {
  if (by === 'project') {
    const project = r.todo.project || (r.lane && !r.lane.startsChats ? r.lane.project : null) || null;
    return project ? { key: project, lane: null, repo: null, project } : { key: '', lane: null, repo: null, project: null };
  }
  return placeIn(r.lane, by);
}

export const TODO_ROWS = rowsOptions('under each todo, when it’s due, its labels, sessions, worktree and PR', 'each todo with its chips at the end, as many as fit, and its PR');

export const TODO_SORTS: { id: TodoSort; label: string; icon: string; title: string }[] = [
  { id: 'status', label: 'Status', icon: 'sort-descending-shapes', title: 'Sort by status: in progress, in review, ready and waiting, each in your order' },
  { id: 'added', label: 'Added', icon: 'sort-descending-numbers', title: 'Sort by when added: the newest todo first' },
];

/** Where a new todo will be linked, when it's made from a worktree or a session. */
export interface ComposerContext {
  worktree?: string;
  session?: string;
  /** How the chip names it. */
  label: string;
}

interface ComposerProps {
  value: string;
  onChange: (value: string) => void;
  context: ComposerContext | null;
  onClearContext: () => void;
  onCreate: (title: string) => void;
  /** Where it goes, when that isn't the project showing. */
  where: string | null;
  /** Left with nothing in it, or put away with Escape: the Todo list hides it again. */
  onLeave?: () => void;
}

/** The box at the top of the list, while you add one. Return adds the todo and keeps the box for
 *  the next one. */
export const TodoComposer = forwardRef<HTMLInputElement, ComposerProps>(function TodoComposer({ value, onChange, context, onClearContext, onCreate, where, onLeave }, ref) {
  const leaveAfterPress = usePressedLeave(onLeave);
  return (
    <form
      className="ca-todonew"
      onSubmit={(e) => {
        e.preventDefault();
        if (value.trim()) onCreate(value.trim());
      }}
    >
      <Icon name="plus" size={14} />
      <input
        ref={ref}
        value={value}
        onChange={(e) => onChange(e.target.value)}
        placeholder={context ? 'What needs doing there?' : 'New todo'}
        aria-label="New todo"
        spellCheck
        onBlur={(e) => {
          if (!value.trim() && !context) leaveAfterPress(e.currentTarget);
        }}
        onKeyDown={(e) => {
          if (e.key === 'Escape') {
            e.preventDefault();
            e.stopPropagation();
            onChange('');
            onClearContext();
            onLeave?.();
            e.currentTarget.blur();
          }
        }}
      />
      {context && (
        <Chip className="ca-todonew-ctx" title={`The new todo is linked to ${context.label}`} remove={{ label: "Don't link it", run: onClearContext }}>
          <Icon name="link" size={12} />
          <span>{middleTruncate(context.label, 32)}</span>
        </Chip>
      )}
      {where && <span className="ca-todonew-where">in {where}</span>}
      {value.trim() ? <Kbd keys={['⏎']} /> : !context && <Kbd keys={['N']} />}
    </form>
  );
});

/**
 * Leaves the box (`onLeave`) as it's left empty: at once when the keyboard took the focus away, but
 * when a press elsewhere did, only once that press is done, so what was pressed is still under the
 * pointer for its click: hidden at the press, the box would move the list up from under it. Not if
 * the box has the caret again by then, or words in it.
 */
export function usePressedLeave(onLeave: (() => void) | undefined) {
  const pressed = useRef(false);
  useEffect(() => {
    const down = () => void (pressed.current = true);
    const up = () => void (pressed.current = false);
    window.addEventListener('pointerdown', down, true);
    window.addEventListener('pointerup', up, true);
    window.addEventListener('pointercancel', up, true);
    return () => {
      window.removeEventListener('pointerdown', down, true);
      window.removeEventListener('pointerup', up, true);
      window.removeEventListener('pointercancel', up, true);
    };
  }, []);
  return (input: HTMLInputElement) => {
    // Not a box already put away and opened again (a new input) meanwhile.
    const leave = () => {
      if (input.isConnected && document.activeElement !== input && !input.value.trim()) onLeave?.();
    };
    if (!pressed.current) return leave();
    // After the press's click, which comes in the same task as its pointerup.
    const done = () => {
      window.removeEventListener('pointerup', done, true);
      window.removeEventListener('pointercancel', done, true);
      setTimeout(leave, 0);
    };
    window.addEventListener('pointerup', done, true);
    window.addEventListener('pointercancel', done, true);
  };
}

interface TodoRowProps {
  item: TodoItem;
  /** The section it's listed in. */
  section: TodoSectionId;
  domId: string;
  now: number;
  /** On one line: its title and description, then its chips at the end. */
  slim: boolean;
  /** Sorted by when added, its age says when it was added, not when it was last active. */
  added: boolean;
  selected: boolean;
  onSelect: (how: SelectHow) => void;
  onOpen: () => void;
  onContextMenu: () => void;
  onOpenSession: (lane: Lane, session: Session) => void;
  /** A click on its PR's chip: the PR in the panel beside the list. A double-click opens it on
   *  GitHub (`onOpenPr`). */
  onShowPr: (pr: Pr) => void;
  onOpenPr: (pr: Pr) => void;
  onFilterLabel: (label: Label) => void;
  /** The open todos it waits on. */
  blocked: Todo[];
  /** Jev says its work looks done. */
  hint?: TodoHint;
  drag?: DragProps;
  /** The worktree whose heading it's under, which its row then leaves out. */
  under?: string;
}

/** A todo in the list: its title and the start of its description, then when it's due, its labels,
 *  what it waits on, the sessions on it and the worktrees and PR it's in. On one line (`slim`) its
 *  title is followed by what it waits on, then TodoEnd.tsx. */
function TodoRow({ item, section, domId, now, slim, added, selected, onSelect, onOpen, onContextMenu, onOpenSession, onShowPr, onOpenPr, onFilterLabel, blocked, hint, drag, under }: TodoRowProps) {
  const { todo } = item;
  const shownProject = useContext(ProjectShown);
  const pr = todoPr(item);
  const detail = descriptionLine(todo.description);
  const { shown: sessions, rest: moreSessions } = todoRowSessions(item.sessions, slim);
  const lanes = todoRowLanes(item.places.map((p) => p.lane), todo.project, shownProject, under);
  const waiting = todo.pending.length > 0;
  const says = todoSays(todo, blocked);
  const attached = attachmentsIn(todo.description);
  const chips = (
    <>
      <ProjectTag project={todo.project} />
      <DueChip todo={todo} now={now} />
      {item.labels.map((l) => (
        <LabelChip key={l.id} label={l} title={`Double-click to show only “${l.name}”`} onClick={() => onFilterLabel(l)} inRow />
      ))}
      {todo.waiting && todo.status !== 'done' && (
        <Chip className="ca-todorow-blocked" title={`Marked as waiting${todo.waiting.since > 0 ? ` ${ago(todo.waiting.since, now)} ago` : ''}${todo.waiting.note ? `: ${todo.waiting.note}` : '.'}`}>
          <Icon name="hourglass" size={12} />
          <span className="ca-todorow-blocked-text">{todo.waiting.note ? `Waiting for ${todo.waiting.note}` : 'Marked as waiting'}</span>
        </Chip>
      )}
      {blocked.length > 0 && todo.status !== 'done' && (
        <Chip className="ca-todorow-blocked" title={`Waits on ${blocked.map((t) => `“${t.title || 'Untitled'}”`).join(', ')}, not done yet.`}>
          <Icon name="lock" size={12} />
          <span className="ca-todorow-blocked-text">{blocked.length === 1 ? `Waiting on ${blocked[0].title || 'Untitled'}` : `Waiting on ${blocked.length} todos`}</span>
        </Chip>
      )}
      {todo.review && todo.status !== 'done' && (
        <Chip className="ca-todorow-review" title={`Marked as ready for review${todo.review.since > 0 ? ` ${ago(todo.review.since, now)} ago` : ''}${todo.review.note ? `: ${todo.review.note}` : '.'}`}>
          <Icon name="eye" size={12} />
          <span className="ca-todorow-blocked-text">{todo.review.note ? `Review ${todo.review.note}` : 'Ready for review'}</span>
        </Chip>
      )}
      {hint && todo.status !== 'done' && (
        <Chip className="ca-todorow-done" title={`Looks done: ${hint.why}. Mark it done, or say not yet, in the panel.`}>
          <Icon name="check" size={12} />
          Looks done
        </Chip>
      )}
      {!slim && attached.length > 0 && (
        <Chip className="ca-todorow-attached" title={attached.map((a) => (a.kind === 'image' ? 'Image' : a.name)).join('\n')}>
          <Icon name="paperclip" size={12} />
          {attached.length}
        </Chip>
      )}
      {sessions.map(({ lane, session }) => (
        <HarnessChip key={session.key} session={session} named onOpen={() => onOpenSession(lane, session)} />
      ))}
      <MoreChip names={moreSessions.map(({ session }) => `${session.title} · ${session.account}`)} />
      {waiting && (
        <Chip className="ca-todorow-waiting" title="Started in an app. The session is linked when it shows up.">
          <Icon name="clock" size={12} />
          Waiting for the session
        </Chip>
      )}
    </>
  );
  // Its project is said once, on its tag, and its worktrees in it don't say it again.
  const places = (
    <ProjectSaidHere project={todo.project}>
      {lanes.slice(0, 2).map((l) => (
        <WorktreeChip key={l.id} lane={l} short />
      ))}
      <MoreChip names={lanes.slice(2).map((l) => l.callsign)} />
    </ProjectSaidHere>
  );
  const prChip = pr && <PrChip pr={pr} compact onShow={() => onShowPr(pr)} onOpen={() => onOpenPr(pr)} inRow />;
  return (
    <Row
      id={domId}
      selected={selected}
      className={cx('ca-lane', 'is-item', 'ca-todorow', slim && 'is-slim', `is-${todo.status}`)}
      drag={drag}
      // ⌘ adds it to the ones picked or leaves it out, ⇧ picks the rows up to it. A right-click
      // leaves the selection alone: on a picked row, the menu is for all of them.
      onSelect={(e) => onSelect(selectHow(e))}
      onOpen={(e) => {
        if (!cmd(e) && !e.shiftKey) onOpen();
      }}
      onMenu={onContextMenu}
    >
      <div className="ca-seg ca-seg-glyph">
        <TodoGlyph status={todo.status} waiting={section === 'waiting'} review={section === 'review'} />
      </div>
      <div className="ca-seg ca-seg-main">
        <div className="ca-lane-line1">
          <span className="ca-lane-headline ca-todorow-title">{todo.title || 'Untitled'}</span>
          {(slim ? says : detail) && <span className="ca-lane-detail">{slim ? says : detail}</span>}
          {slim && (
            <TodoEnd item={item} now={now} hint={hint} onOpenSession={onOpenSession} onShowPr={onShowPr} onOpenPr={onOpenPr} onFilterLabel={onFilterLabel} />
          )}
        </div>
        {!slim && (
          <div className="ca-lane-line2">
            <span className="ca-chips ca-lane-lead">{chips}</span>
            <span className="ca-lane-right">
              {places}
              {prChip}
            </span>
          </div>
        )}
      </div>
      <div className="ca-seg ca-seg-age" title={added ? `Added ${absolute(todo.createdAt)}, which sets its place in the list. Last active ${absolute(item.lastActivity)}.` : absolute(item.lastActivity)}>
        {ago(added ? todo.createdAt : item.lastActivity, now)}
      </div>
    </Row>
  );
}

interface TodoViewProps {
  sections: TodoSection[];
  /** The todos grouped instead, when the list is grouped (groups.ts), and what the groups'
   *  headings do. */
  groups?: Grouped<TodoSection, TodoItem> | null;
  groupActs?: GroupActs;
  /** Every todo, in any project: what a row waits on can be anywhere. */
  todos: Todo[];
  /** Sorted by when added, the open todos are the newest first. */
  sort: TodoSort;
  /** Two lines a todo, or one. */
  lines: RowLines;
  now: number;
  selectedKey: string | null;
  /** The rows picked together with the selected one, when there are several. */
  picked: Set<string>;
  domId: (row: TodoItem) => string;
  /** Dragging reorders a status's section, which sorting by when added doesn't list. */
  canReorder: boolean;
  onSelect: (row: TodoItem, how: SelectHow) => void;
  onOpen: (row: TodoItem) => void;
  onContextMenu: (row: TodoItem) => void;
  onOpenSession: (lane: Lane, session: Session) => void;
  /** A click on a row's PR chip: the PR in the panel beside the list, the row selected. A
   *  double-click opens it on GitHub (`onOpenPr`). */
  onShowPr: (pr: Pr, row: TodoItem) => void;
  onOpenPr: (pr: Pr) => void;
  onFilterLabel: (label: Label) => void;
  /** Moves a todo to insertion point `index` among the section's rows. */
  onMove: (section: TodoSectionId, id: string, index: number) => void;
  showDone: boolean;
  onToggleDone: () => void;
  showArchived: boolean;
  onToggleArchived: () => void;
  /** The box that adds one, shown at the top while you add one (`adding`: New todo or N). */
  composer: ReactNode;
  adding: boolean;
  /** What to say when there's nothing to show. */
  empty: ReactNode;
  /** Todos Jev says look done, by id. */
  hints?: Record<string, TodoHint>;
}

/** A todo's row, as every section lists it: `section` is the one it's listed in, `drag` how it's
 *  dragged, and `under` the worktree whose heading it's under. */
function todoRow(props: TodoViewProps, r: TodoItem, section: TodoSectionId, drag: DragProps, under?: string) {
  const { todos, sort, lines, now, selectedKey, picked, domId, onSelect, onOpen, onContextMenu, onOpenSession, onShowPr, onOpenPr, onFilterLabel } = props;
  return (
    <TodoRow
      key={r.key}
      item={r}
      section={section}
      domId={domId(r)}
      now={now}
      slim={lines === 'one'}
      added={sort === 'added'}
      selected={r.key === selectedKey || picked.has(r.key)}
      onSelect={(how) => onSelect(r, how)}
      onOpen={() => onOpen(r)}
      onContextMenu={() => onContextMenu(r)}
      onOpenSession={onOpenSession}
      onShowPr={(pr) => onShowPr(pr, r)}
      onOpenPr={onOpenPr}
      onFilterLabel={onFilterLabel}
      blocked={blockedBy(r.todo, todos)}
      hint={props.hints?.[r.todo.id]}
      drag={drag}
      under={under}
    />
  );
}

/** A status's section, in your order where it can be reordered (`canReorder`), or with no groups
 *  every open todo under no heading (`ALL_ROWS`), where each todo's box says its status and
 *  nothing is reordered. A heading folds its section, as a group's does (groupPrefs.ts
 *  `sectionFold`); searching opens it. */
function Section({ section, count, props }: { section: Pick<TodoSection, 'id' | 'label'> & { rows: TodoItem[] }; count: number; props: TodoViewProps }) {
  const { todos, canReorder, onMove, groupActs } = props;
  const status = statusSection(section.id) ? section.id : null;
  const rows = section.rows;
  const drag = useTodoDrag(rows, status ? (id, index) => onMove(status, id, index) : undefined);
  const draggable = !!status && canReorder && rows.length > 1;
  const hint = draggable ? <ReorderHint hover /> : undefined;
  const sectionOf = (r: TodoItem) => status ?? itemSection(r, todos);
  const folded = !!status && !!groupActs?.sectionFolded?.(section.id);
  const fold = groupActs?.onFoldSection;
  return (
    <section className="ca-bayblock">
      {status && <SectionHeader label={SECTION_WORD[status]} count={count} hint={folded ? undefined : hint} folded={folded} onToggle={fold && (() => fold(section.id))} />}
      {!folded && (
        <div className="ca-bay-lanes" data-drag-list>
          {rows.map((r, i) => todoRow(props, r, sectionOf(r), drag.rowProps(r.todo.id, draggable ? i : null, rows.length)))}
        </div>
      )}
      {drag.ghost}
    </section>
  );
}

/** Drags for a section's todos: into a new order when `onMove` is given, and out of the window
 *  onto the desktop. */
function useTodoDrag(rows: TodoItem[], onMove?: (id: string, index: number) => void) {
  return useRowDrag({
    onPlace: onMove,
    desktop: (id) => ({ ref: 'todo', key: id }),
    label: (id) => rows.find((r) => r.todo.id === id)?.todo.title || 'Untitled',
  });
}

export function TodoView(props: TodoViewProps) {
  const { sections, groups, groupActs, todos, now, showDone, onToggleDone, showArchived, onToggleArchived, composer, adding, empty } = props;
  const open = sections.filter((s) => s.id !== 'done' && s.id !== 'archived');
  const done = sections.find((s) => s.id === 'done');
  const groupedDone = groups?.apart.find((s) => s.id === 'done');
  const doneRows = groupedDone ? groupedDone.groups.flatMap((g) => g.rows) : (done?.rows ?? []);
  const archivedRows = sections.find((s) => s.id === 'archived')?.rows ?? [];
  const allGroups = groups ? groupsOf(groups) : [];
  const groupDrag = useGroupDrag(allGroups, groupActs);
  const reorderCount = groups ? groups.groups.filter((g) => g.key !== '').length : 0;
  // Grouped, done and archived todos keep no order of yours; they can still go to the desktop.
  const mainGroupDrag = useTodoDrag(groups ? groups.groups.flatMap((g) => g.rows) : []);
  const doneDrag = useTodoDrag(doneRows);
  const archivedDrag = useTodoDrag(archivedRows);
  return (
    <>
      {adding && composer}
      {sections.length === 0 && <div className="ca-board-empty">{empty}</div>}
      {groups && groupActs ? (
        <>
          {groups.groups.map((g, i) => (
            <GroupBlock
              key={`group:${g.key}`}
              g={g}
              acts={groupActs}
              now={now}
              rows={false}
              drag={g.key ? groupDrag.rowProps(g.key, i, reorderCount) : undefined}
              none={noneLabel(g.by, TODO_NONE)}
            >
              {g.rows.map((r) => todoRow(props, r, itemSection(r, todos), mainGroupDrag.rowProps(r.todo.id, null, 0), g.lane?.id))}
            </GroupBlock>
          ))}
          {groupDrag.ghost}
          {mainGroupDrag.ghost}
        </>
      ) : (
        open.map((s) => <Section key={s.id} section={s} count={s.rows.length} props={props} />)
      )}
      {done && (
        <section className="ca-bayblock ca-todo-done">
          <SectionHeader label={SECTION_WORD.done} count={groupedDone ? groupedDone.count : doneRows.length} folded={!showDone} onToggle={onToggleDone} />
          {showDone && (
            <div className="ca-bay-lanes">
              {groupedDone && groupActs
                ? groupedDone.groups.map((g) => (
                    <GroupBlock key={`group:${g.key}`} g={g} acts={groupActs} now={now} rows={false} none={noneLabel(g.by, TODO_NONE)}>
                      {g.rows.map((r) => todoRow(props, r, 'done', doneDrag.rowProps(r.todo.id, null, 0), g.lane?.id))}
                    </GroupBlock>
                  ))
                : doneRows.map((r) => todoRow(props, r, 'done', doneDrag.rowProps(r.todo.id, null, 0)))}
            </div>
          )}
          {doneDrag.ghost}
        </section>
      )}
      {archivedRows.length > 0 && (
        <section className="ca-bayblock ca-todo-archived">
          <SectionHeader label={SECTION_WORD.archived} count={archivedRows.length} folded={!showArchived} onToggle={onToggleArchived} />
          {showArchived && <div className="ca-bay-lanes">{archivedRows.map((r) => todoRow(props, r, 'archived', archivedDrag.rowProps(r.todo.id, null, 0)))}</div>}
          {archivedDrag.ghost}
        </section>
      )}
    </>
  );
}
