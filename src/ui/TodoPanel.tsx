// A todo in the right panel: a header as a PR's and a session's have (its title; where it stands and
// the worktree its work is in; its labels, when it's due and what it waits on, TodoFields.tsx; and
// the sessions on it, a line each, PanelSession.tsx `PanelSessions`), then its status and the
// description with its screenshots.
// Everything saves as you go. Start session opens the new-session sheet with the todo as the
// prompt, and the session it starts is linked to the todo.
// With `[decisions] todos` on, the decision model's suggestions for its project, labels and what it waits on show as
// chips to click, and a todo whose linked work looks done says so, with Mark done and Not yet.
// With several todos picked in the list, `TodoPickPanel` shows them instead, to start in one
// session, in the pick panel every list's picks share (PickPanel.tsx).

import { useEffect, useRef, useState, type MouseEvent, type ReactNode } from 'react';
import { suggestTodo } from '../api';
import { below } from '../contextMenu';
import { absolute, ago, middleTruncate } from '../format';
import { branchLabel } from '../lanes';
import { blockedBy, isOpen, itemSection, SECTION_WORD, sectionOf, STATUSES, STATUS_WORD, todoSuggestions, worthSuggesting, type TodoItem, type TodoOp } from '../todos';
import type { Label, Lane, Session, Todo, TodoHint, TodoSuggested } from '../types';
import { DescriptionEditor, useTodoDraft } from './DescriptionEditor';
import { LaneName } from './LaneName';
import type { PanelHeadOf } from './PanelHead';
import { PanelSessions, TODO_PRIMARY, type ShowSession } from './PanelSession';
import { PickList, PickPanel, PickRow } from './PickPanel';
import { BranchLabel, Button, headerMenu, Icon, Seg } from './primitives';
import { ProjectSaidHere, ProjectTag } from './ProjectSaid';
import { AddChip, TodoGlyph } from './TodoBits';
import { TodoFields } from './TodoFields';
import { keysIn } from '../platform';

/** How long the title and description have to rest before Jev is asked about them. */
const SUGGEST_AFTER_MS = 800;

/** Jev's suggestions for a todo, asked once its title says something and typing has paused, and
 *  again when the title, description or project change. A failure (no key, off) shows nothing. */
function useSuggested(todo: Todo, on: boolean): TodoSuggested | null {
  const [got, setGot] = useState<{ for: string; s: TodoSuggested } | null>(null);
  const key = on && isOpen(todo) && worthSuggesting(todo) ? [todo.id, todo.project, todo.title, todo.description].join('\n') : null;
  const latest = useRef(todo);
  latest.current = todo;
  useEffect(() => {
    if (!key) return;
    let live = true;
    const id = window.setTimeout(() => {
      const t = latest.current;
      suggestTodo(t.id, t.title, t.description, t.project)
        .then((s) => live && setGot({ for: key, s }))
        // The engine answers with an error when there's nothing to ask (one project, no labels,
        // no other todos) as well as when Jev fails, so a failure can't be told from nothing to
        // say: the chips just don't come.
        .catch(() => {});
    }, SUGGEST_AFTER_MS);
    return () => {
      live = false;
      window.clearTimeout(id);
    };
  }, [key]);
  return got && got.for === key ? got.s : null;
}

/** The title, as a heading you can type in. Return or leaving it saves. */
export function TitleField({ value, onSave }: { value: string; onSave: (title: string) => void }) {
  const [focused, setFocused] = useState(false);
  const [draft, setDraft] = useTodoDraft(value, focused);
  const ref = useRef<HTMLTextAreaElement>(null);
  // The latest save, so a new board (and with it a new callback) doesn't restart the wait.
  const save = useRef(onSave);
  save.current = onSave;
  // Escape puts the title back; the blur that follows mustn't save what it replaced.
  const cancelled = useRef(false);
  const latest = useRef({ draft, value, focused });
  latest.current = { draft, value, focused };
  useEffect(() => {
    if (!focused || draft.trim() === value.trim()) return;
    const id = window.setTimeout(() => save.current(draft), 600);
    return () => window.clearTimeout(id);
  }, [draft, focused, value]);
  // Selecting another todo swaps the panel before this field sees a blur: save what's typed.
  useEffect(
    () => () => {
      const l = latest.current;
      if (l.focused && !cancelled.current && l.draft.trim() !== l.value.trim()) save.current(l.draft);
    },
    [],
  );
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    // Its height is its border's too (border-box), a pixel above and below what scrollHeight says.
    const fit = () => {
      el.style.height = 'auto';
      el.style.height = `${el.scrollHeight + 2}px`;
      // Past the one line a panel's head has for it, which shows the rest once it's pointed at.
      el.toggleAttribute('data-long', el.scrollHeight > 44);
    };
    fit();
    // The same words take more lines when the field narrows: the chevron coming in beside it as
    // the first worktree or session is linked, or a narrower panel. Its own height changing as it
    // fits is no reason to fit it again.
    let width = el.clientWidth;
    const observer = new ResizeObserver(() => {
      if (el.clientWidth === width) return;
      width = el.clientWidth;
      fit();
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, [draft]);
  return (
    <textarea
      ref={ref}
      className="ca-todoinsp-title"
      value={draft}
      rows={1}
      spellCheck
      placeholder="Untitled"
      aria-label="Title"
      onFocus={() => {
        cancelled.current = false;
        setFocused(true);
      }}
      onChange={(e) => setDraft(e.target.value.replace(/\n/g, ' '))}
      onBlur={() => {
        setFocused(false);
        if (!cancelled.current && draft.trim() !== value.trim()) onSave(draft);
      }}
      onKeyDown={(e) => {
        if (e.key === 'Enter' || e.key === 'Escape') {
          e.preventDefault();
          e.stopPropagation();
          if (e.key === 'Escape') {
            cancelled.current = true;
            setDraft(value);
          }
          ref.current?.blur();
        }
      }}
    />
  );
}

/** What a linked worktree says of itself: its PR, else its branch when that says more. */
function placeNote(lane: Lane): string | null {
  const branch = branchLabel(lane);
  if (lane.pr) return `#${lane.pr.number}`;
  return branch && branch !== lane.callsign ? middleTruncate(branch, 28) : null;
}

/** What its ⋯ says it has. */
const MENU_HAS = 'Move, copy, archive or delete';

interface TodoPanelProps {
  item: TodoItem;
  /** Every todo, in any project, for what this one waits on and what waits on it. */
  todos: Todo[];
  /** Shows another todo, from Waits on or Needed by. */
  onShowTodo: (todo: Todo) => void;
  /** Every label, in your order. */
  labels: Label[];
  lanes: Map<string, Lane>;
  now: number;
  onRun: (op: TodoOp) => void;
  /** Opens the new-session sheet for this todo. */
  onStart: () => void;
  /** A click on a session: it shows in Sessions. A hover shows it in the peek beside the panel
   *  (PanelSession.tsx `PeekOnHover`). */
  onShowSession: ShowSession;
  /** Opens a session where it runs. */
  onOpenSession: (lane: Lane, session: Session) => void;
  onShowLane: (lane: Lane) => void;
  /** Right-click on a linked worktree; `linked` when it's linked itself, not through a session. */
  onLaneMenu: (lane: Lane, linked: boolean) => void;
  onSessionMenu: (lane: Lane, session: Session) => void;
  /** Link…: a menu of worktrees and sessions, dropped from the button. */
  onLinkMenu: (at: { x: number; y: number }) => void;
  /** The ⋯ button: move, copy, delete. */
  onMoreMenu: (at: { x: number; y: number }) => void;
  /** Right-click on its header, the title too unless you're typing in it: the todo's menu, as
   *  its row has it. */
  onMenu?: () => void;
  /** Right-click on a label in the picker. */
  onLabelMenu: (label: Label, rename: () => void) => void;
  onError: (message: string) => void;
  /** Jev says its work looks done. */
  hint?: TodoHint | null;
  onDismissHint?: () => void;
  /** `[decisions] todos` is on: ask the decision model for its project, labels and what it waits on. */
  suggest?: boolean;
  /** The projects a todo can be in. */
  projects?: string[];
  /** Open the due date's picker, as Pick a date… in its menu and D in the list ask. */
  pickDue?: boolean;
  /** The picker opened for `pickDue`. */
  onPickDue?: () => void;
  /** Its panel's head in the main window (TodoStrip.tsx), which has its title and its menu, and
   *  starts a session on it; a card has a strip of its own over the card. */
  strip?: (head: PanelHeadOf) => ReactNode;
}

export function TodoPanel({ item, todos, onShowTodo, labels, lanes, now, onRun, onStart, onShowSession, onOpenSession, onShowLane, onLaneMenu, onSessionMenu, onLinkMenu, onMoreMenu, onMenu, onLabelMenu, onError, hint, onDismissHint, suggest = false, projects = [], pickDue = false, onPickDue, strip }: TodoPanelProps) {
  const { todo } = item;
  const section = itemSection(item, todos);
  const update = (patch: Extract<TodoOp, { op: 'update' }>['patch']) => onRun({ op: 'update', id: todo.id, patch });
  // The section where it says more than the status switch (STATUS_WORD's In progress and Done).
  const sectionSays = SECTION_WORD[section] !== STATUS_WORD[todo.status];
  const changedApart = todo.updatedAt > todo.createdAt && ago(todo.updatedAt, now) !== ago(todo.createdAt, now);
  const waiting = todo.pending.map((p) => ({ p, lane: lanes.get(p.lane) }));
  const suggested = useSuggested(todo, suggest);
  const offer = suggested ? todoSuggestions(suggested, todo, labels, todos, projects) : null;
  // The worktree the work is in: its primary session's while that runs, else the one its actions use.
  const home = item.primary?.lane ?? item.lane;
  const linkedTo = (lane: Lane) => !!item.places.find((p) => p.lane.id === lane.id)?.linked;
  const link = (e: MouseEvent<HTMLButtonElement>) => onLinkMenu(below(e.currentTarget));
  const mark = <TodoGlyph status={todo.status} waiting={section === 'waiting'} review={section === 'review'} size={14} />;
  const name = <TitleField value={todo.title} onSave={(title) => update({ title })} />;

  return (
    <aside className="ca-insp ca-todoinsp" aria-label="Todo details">
      {strip?.({ mark, name: <><h3 aria-hidden="true">{todo.title || 'Untitled'}</h3>{name}</>, onMenu: (at) => (at ? onMoreMenu(at) : onMenu?.()), menuTitle: MENU_HAS })}
      <div className="ca-insp-body">
      <header className="ca-todoinsp-head" onContextMenu={headerMenu(onMenu)}>
        {!strip && (
          <div className="ca-todoinsp-top">
            {mark}
            {name}
            <div className="ca-todoinsp-tools">
              <Button variant="ghost" size="sm" icon="dots" aria-label="More" aria-haspopup="menu" title={MENU_HAS} onClick={(e) => onMoreMenu(below(e.currentTarget))} />
            </div>
          </div>
        )}
        <div className="ca-todoinsp-meta">
          {/* Its section where that says more than the status switch below (Ready, Waiting, In
              review), and when it changed where that's another time than when it was added. */}
          {sectionSays && (
            <>
              <span>{SECTION_WORD[section]}</span>
              <span aria-hidden="true">·</span>
            </>
          )}
          {todo.project && <span>{todo.project}</span>}
          {home && (
            <>
              {/* In its project, the worktree is a step into it. */}
              {todo.project && <span aria-hidden="true">{home.project === todo.project ? '/' : '·'}</span>}
              <ProjectSaidHere project={todo.project}>
                <LaneName lane={home} withDevice note={placeNote(home)} onShow={() => onShowLane(home)} onMenu={() => onLaneMenu(home, linkedTo(home))} />
              </ProjectSaidHere>
              {home.branch && (
                <>
                  <span aria-hidden="true">·</span>
                  <BranchLabel branch={home.branch} />
                </>
              )}
            </>
          )}
          {(todo.project || home) && <span aria-hidden="true">·</span>}
          <span title={[`Added ${absolute(todo.createdAt)}`, changedApart && `changed ${absolute(todo.updatedAt)}`, todo.doneAt && `done ${absolute(todo.doneAt)}`].filter(Boolean).join(', ')}>
            {todo.doneAt ? `done ${ago(todo.doneAt, now)} ago` : changedApart ? `changed ${ago(todo.updatedAt, now)} ago` : `added ${ago(todo.createdAt, now)} ago`}
          </span>
          {offer?.project && (
            <button type="button" className="ca-tag ca-suggestchip" title="Suggested. Click to move it there." onClick={() => update({ project: offer.project ?? undefined })}>
              <Icon name="sparkles" size={11} />
              {todo.project ? `Move to ${offer.project}?` : `In ${offer.project}?`}
            </button>
          )}
        </div>
        <TodoFields key={todo.id} todo={todo} todos={todos} labels={labels} now={now} offer={offer} onRun={onRun} onShowTodo={onShowTodo} onLabelMenu={onLabelMenu} pickDue={pickDue} onPickDue={onPickDue}>
          {item.places.length === 0 && (
            <AddChip icon="link" label="Link a worktree or session" title={keysIn('Link a worktree or session you already have. A session started from this todo (⌘N) is linked by itself.')} open={false} onToggle={link} />
          )}
        </TodoFields>
        {item.places.length > 0 && (
          <PanelSessions
            key={`${todo.id}:sessions`}
            places={item.places.map((p) => ({ lane: p.lane, sessions: p.sessions, note: placeNote(p.lane) }))}
            label="Its sessions"
            project={todo.project}
            now={now}
            home={home?.id}
            primary={item.primary && { key: item.primary.session.key, means: TODO_PRIMARY }}
            onShowLane={onShowLane}
            onLaneMenu={(lane) => onLaneMenu(lane, linkedTo(lane))}
            onShowSession={onShowSession}
            onOpenSession={onOpenSession}
            onSessionMenu={onSessionMenu}
          >
            <button type="button" className="ca-pslines-link" title="Link another worktree or session" onClick={link}>
              <Icon name="link" size={11} />
              Link
            </button>
          </PanelSessions>
        )}
        {waiting.map(({ p, lane }) => (
          <p key={`${p.lane}@${p.at}`} className="ca-todoinsp-waiting">
            <Icon name="clock" size={12} />
            <span>
              Waiting for the new {p.harness === 'codex' ? 'Codex thread' : p.harness === 'opencode' ? 'OpenCode session' : 'Claude session'} in {lane?.callsign ?? 'its worktree'} to show up. Started {ago(p.at, now)} ago.
            </span>
          </p>
        ))}
      </header>
      <div className="ca-insp-actions ca-todoinsp-actions">
        {/* While its primary session runs, its line in the header shows it, and another start is
            ⌘N or the todo's menu, so the way on isn't a button here. In the main window the
            panel's head has Start. */}
        {!item.primary && !strip && (
          <Button variant="primary" icon="player-play" title={keysIn('Start a session for this todo (⌘N). ⌘-click other todos in the list to start them with it, in one session.')} onClick={onStart}>
            Start session
          </Button>
        )}
        <Seg label="Status" options={STATUSES.map((st) => ({ id: st, label: STATUS_WORD[st] }))} value={todo.status} onPick={(status) => update({ status })} />
      </div>

      {hint && todo.status !== 'done' && (
        <div className="ca-todohint" role="status">
          <Icon name="check" size={14} />
          <span className="ca-todohint-text">
            <b>Looks done</b>
            <span title={`${Math.round(hint.p * 100)}% sure`}>{hint.why}</span>
          </span>
          <Button size="sm" onClick={() => update({ status: 'done' })}>
            Mark done
          </Button>
          <Button variant="ghost" size="sm" title="Asks again once something linked to it moves on" onClick={onDismissHint}>
            Not yet
          </Button>
        </div>
      )}

      <section className="ca-insp-sec">
        <h4 className="ca-label">Description</h4>
        <DescriptionEditor key={todo.id} value={todo.description} onSave={(description) => update({ description })} onError={onError} />
      </section>
      </div>
    </aside>
  );
}

interface TodoPickPanelProps {
  /** The todos picked, in the list's order, which is how the prompt numbers them. */
  items: TodoItem[];
  /** Every todo, in any project, for what each waits on. */
  todos: Todo[];
  /** Opens the quick panel for one session on all of them. */
  onStart: () => void;
  /** Selects only this one. */
  onShow: (item: TodoItem) => void;
  /** Takes it out of the ones picked. */
  onLeaveOut: (item: TodoItem) => void;
  /** The ⋯ button and a right-click on the header: status, copy as prompt, delete. */
  onMoreMenu: (at?: { x: number; y: number }) => void;
}

/** Several todos picked in the list (⌘-click, ⇧-click), in the pick panel (PickPanel.tsx): one
 *  session for all of them, started on one prompt that has each, numbered as listed here, and
 *  linked to each. */
export function TodoPickPanel({ items, todos, onStart, onShow, onLeaveOut, onMoreMenu }: TodoPickPanelProps) {
  const ids = items.map((r) => r.todo.id);
  return (
    <PickPanel
      label="Selected todos"
      icon="list-check"
      head={`${items.length} todos`}
      help="⌘-click adds a todo or leaves it out, ⇧-click adds a run of them. Esc goes back to one."
      moreTitle="Status, copy as prompt or IDs, delete"
      onMoreMenu={onMoreMenu}
      actions={
        <>
          <div className="ca-insp-actions ca-todoinsp-actions">
            <Button variant="primary" icon="player-play" title={keysIn('Start one session for all of them (⌘N)')} onClick={onStart}>
              Start one session
            </Button>
          </div>
          <p className="ca-todopick-note">The session starts on one prompt with each todo in it, numbered as below, and it’s linked to all {items.length}.</p>
        </>
      }
    >
      <PickList label="In the prompt" numbered>
        {items.map((r, i) => {
          const t = r.todo;
          const title = t.title || 'Untitled';
          // What it waits on outside the ones picked: those are done together.
          const open = t.status === 'done' ? [] : blockedBy(t, todos).filter((w) => !ids.includes(w.id));
          return (
            <PickRow key={r.key} n={i + 1} lead={<TodoGlyph status={t.status} waiting={sectionOf(t, todos) === 'waiting'} size={12} />} name={title} title={`${title}. Click to show only this todo.`} onShow={() => onShow(r)} onLeaveOut={() => onLeaveOut(r)}>
              <ProjectTag project={t.project} />
              {open.length > 0 && (
                <span className="ca-todopick-flag" title={`Waits on ${open.map((w) => `“${w.title || 'Untitled'}”`).join(', ')}, not done yet.`}>
                  <Icon name="lock" size={12} />
                </span>
              )}
              {t.waiting && t.status !== 'done' && (
                <span className="ca-todopick-flag" title={`${t.waiting.note ? `Waiting for ${t.waiting.note}` : 'Marked as waiting'}. Starting a session on it ends the wait.`}>
                  <Icon name="hourglass" size={12} />
                </span>
              )}
              {r.sessions.length > 0 && (
                <span className="ca-todopick-sessions" title={r.sessions.map(({ session }) => `${session.account} · ${session.title}`).join('\n')}>
                  {r.sessions.length === 1 ? '1 session' : `${r.sessions.length} sessions`}
                </span>
              )}
            </PickRow>
          );
        })}
      </PickList>
    </PickPanel>
  );
}
