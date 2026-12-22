// What a todo's panel says of the todo itself, in one line under where it stands (TodoPanel.tsx), as a
// session's header has its labels among its chips: its labels, when it's due, what it waits on (other
// todos, and what it's marked as waiting for) and the todos that wait on it, with Add after them for
// what it has none of. Add asks which, then picks it; the due date's chip changes its day. Every
// picker drops under the line, level with what opened it. With `[decisions] todos` on, the decision
// model's suggestions are among them, as chips to click.

import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from 'react';
import { dayKey, dueChoices, dueDate, dueWords } from '../due';
import { ago, middleTruncate } from '../format';
import { keysIn } from '../platform';
import { cantWaitOn, dependents, depsOf, isOpen, newId, nextColor, STATUS_WORD, waitsOnTodos, type TodoOp } from '../todos';
import type { Label, Todo } from '../types';
import { LabelPicker, PickerBox, PickerFilter } from './LabelPicker';
import { Button, Chip, cx, Icon } from './primitives';
import { AddChip, LabelChip, TodoGlyph } from './TodoBits';

/** Pick a todo for this one to wait on, or type what else it waits for: a person, a release.
 *  Done and archived ones and this one aren't offered; ones that already wait on this one are shown greyed,
 *  since waiting on them would make a loop. */
function WaitPicker({ todo, todos, onPick, onWaitFor, onClose }: { todo: Todo; todos: Todo[]; onPick: (id: string) => void; onWaitFor: (note: string) => void; onClose: () => void }) {
  const [query, setQuery] = useState('');
  const q = query.trim().toLowerCase();
  const offered = todos
    .filter((t) => t.id !== todo.id && isOpen(t) && !depsOf(todo).includes(t.id))
    .map((t) => ({ t, why: cantWaitOn(todo, t, todos) }))
    .filter(({ t }) => (t.title || 'Untitled').toLowerCase().includes(q))
    // The todo's own project first; the rest keep your order.
    .sort((a, b) => Number(a.t.project !== todo.project) - Number(b.t.project !== todo.project));
  const first = offered.find((o) => !o.why);
  // A done todo can't be marked as waiting.
  const note = todo.status !== 'done' ? query.replace(/\s+/g, ' ').trim() : '';
  return (
    <PickerBox label="Waits on" className="ca-waitpick" onClose={onClose}>
      <PickerFilter
        value={query}
        placeholder={todo.status !== 'done' ? 'Find a todo, or say what else' : 'Find a todo'}
        onChange={setQuery}
        onEnter={() => {
          if (first) {
            onPick(first.t.id);
            setQuery('');
          } else if (note) {
            onWaitFor(note);
            onClose();
          }
        }}
        onClose={onClose}
      />
      <div className="ca-labelpick-list">
        {offered.map(({ t, why }) => (
          <button
            key={t.id}
            type="button"
            className="ca-menu-item"
            disabled={!!why}
            title={why ? `${why}: waiting on it would make a loop.` : undefined}
            onClick={() => {
              onPick(t.id);
              setQuery('');
            }}
          >
            <TodoGlyph status={t.status} />
            <span className="ca-menu-label">{t.title || 'Untitled'}</span>
            {why ? <span className="ca-waitpick-note">{why}</span> : t.project !== todo.project && t.project ? <span className="ca-waitpick-note">{t.project}</span> : null}
          </button>
        ))}
        {offered.length === 0 && <p className="ca-labelpick-note">{q ? 'No open todo matches.' : 'No other open todos.'}</p>}
        {note && (
          <button
            type="button"
            className="ca-menu-item"
            onClick={() => {
              onWaitFor(note);
              onClose();
            }}
          >
            <Icon name="hourglass" size={14} />
            <span className="ca-menu-label">Wait for “{note}”</span>
          </button>
        )}
      </div>
      {todo.status !== 'done' && !note && <p className="ca-labelpick-note">Or type what else it waits for: a person’s answer, a release, a date.</p>}
    </PickerBox>
  );
}

/** Pick the day a todo is due: today, tomorrow, the coming Friday or Monday, or any day in the
 *  date field, which takes the keyboard (⏎ sets it). */
function DuePicker({ due, now, onPick, onClose }: { due: string | null; now: number; onPick: (due: string | null) => void; onClose: () => void }) {
  const [day, setDay] = useState(due ?? dayKey(now));
  const pick = (d: string | null) => {
    onPick(d);
    onClose();
  };
  return (
    <PickerBox label="Due date" className="ca-duepick" onClose={onClose}>
      <form
        className="ca-duepick-day"
        onSubmit={(e) => {
          e.preventDefault();
          if (dueDate(day)) pick(day);
        }}
      >
        <input
          type="date"
          className="ca-labelpick-input"
          aria-label="Due on"
          value={day}
          autoFocus
          onChange={(e) => setDay(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Escape') {
              e.preventDefault();
              e.stopPropagation();
              onClose();
            }
          }}
        />
        <Button type="submit" size="sm" variant="primary" disabled={!dueDate(day) || day === due}>
          Set
        </Button>
      </form>
      <div className="ca-labelpick-list">
        {dueChoices(now).map((c) => (
          <button key={c.due} type="button" role="menuitemradio" aria-checked={due === c.due} className="ca-menu-item" onClick={() => pick(c.due)}>
            <span className="ca-labelpick-check">{due === c.due && <Icon name="check" size={14} stroke={2} />}</span>
            <span className="ca-menu-label">{c.label}</span>
            <span className="ca-waitpick-note">{dueDate(c.due)?.toLocaleDateString('en-US', { weekday: 'short', month: 'short', day: 'numeric' })}</span>
          </button>
        ))}
        {due && (
          <button type="button" className="ca-menu-item" onClick={() => pick(null)}>
            <span className="ca-labelpick-check">
              <Icon name="x" size={12} stroke={2} />
            </span>
            <span className="ca-menu-label">Remove due date</span>
          </button>
        )}
      </div>
    </PickerBox>
  );
}

/** Another todo: one this waits on, or that waits on this, as `says` puts it before its title.
 *  Click it to show it. */
function TodoRef({ todo, says, onShow, onRemove }: { todo: Todo; says: string; onShow: (t: Todo) => void; onRemove?: () => void }) {
  const title = todo.title || 'Untitled';
  return (
    <Chip kind="label" className={`ca-todoref is-${todo.status}`} remove={onRemove && { label: `Stop waiting on ${title}`, title: 'Stop waiting on it', run: onRemove }}>
      <button type="button" className="ca-todoref-show" title={`${says} “${title}”: ${STATUS_WORD[todo.status].toLowerCase()}. Click to show it.`} onClick={() => onShow(todo)}>
        <TodoGlyph status={todo.status} size={11} />
        <span className="ca-todoref-says">{says}</span>
        <span className="ca-todoref-title">{title}</span>
      </button>
    </Chip>
  );
}

/** What Add offers, before the picker for the one asked for. */
function AddMenu({ due, onPick, onClose }: { due: boolean; onPick: (what: 'label' | 'due' | 'wait') => void; onClose: () => void }) {
  return (
    <PickerBox label="Add to it" className="ca-todoadd" onClose={onClose}>
      <button type="button" className="ca-menu-item" autoFocus onClick={() => onPick('label')}>
        <Icon name="tag" size={14} />
        <span className="ca-menu-label">Label…</span>
      </button>
      {!due && (
        <button type="button" className="ca-menu-item" onClick={() => onPick('due')}>
          <Icon name="calendar" size={14} />
          <span className="ca-menu-label">Due date…</span>
          <span className="ca-waitpick-note">{keysIn('D')}</span>
        </button>
      )}
      <button type="button" className="ca-menu-item" onClick={() => onPick('wait')}>
        <Icon name="lock" size={14} />
        <span className="ca-menu-label">What it waits on…</span>
      </button>
    </PickerBox>
  );
}

export interface TodoFieldsProps {
  todo: Todo;
  /** Every todo, in any project, for what this one waits on and what waits on it. */
  todos: Todo[];
  /** Every label, in your order. */
  labels: Label[];
  now: number;
  /** What the decision model suggests, to click. */
  offer: { labels: Label[]; dependsOn: Todo[] } | null;
  onRun: (op: TodoOp) => void;
  /** Shows another todo, one it waits on or that waits on it. */
  onShowTodo: (todo: Todo) => void;
  /** Right-click on a label in the picker. */
  onLabelMenu: (label: Label, rename: () => void) => void;
  /** Open the due date's picker, as Pick a date… in its menu and D in the list ask. */
  pickDue?: boolean;
  /** The picker opened for `pickDue`. */
  onPickDue?: () => void;
  /** What goes after Add: the way to link a session while there's none to list. */
  children?: ReactNode;
}

export function TodoFields({ todo, todos, labels, now, offer, onRun, onShowTodo, onLabelMenu, pickDue = false, onPickDue, children }: TodoFieldsProps) {
  // What's open under the line: Add's menu, or the picker for one of them; and how far along the
  // line what opened it is, which the box keeps to as chips come and go before it.
  const [open, setOpen] = useState<'menu' | 'label' | 'due' | 'wait' | null>(null);
  const [at, setAt] = useState(0);
  const line = useRef<HTMLDivElement>(null);
  const close = () => setOpen(null);
  const toggle = (what: 'menu' | 'due', from: Element | null | undefined) => {
    const chip = from?.closest<HTMLElement>('.ca-chip, .ca-labelchip');
    setAt(chip?.offsetLeft ?? 0);
    setOpen((was) => (was && (what === 'menu' || was === what) ? null : what));
  };
  useEffect(() => {
    if (!pickDue) return;
    const add = line.current?.querySelector<HTMLElement>('.ca-duenote, .ca-todoadd-chip > .ca-labelchip');
    setAt(add?.offsetLeft ?? 0);
    setOpen('due');
    onPickDue?.();
  }, [pickDue, onPickDue]);
  const update = (patch: Extract<TodoOp, { op: 'update' }>['patch']) => onRun({ op: 'update', id: todo.id, patch });
  const toggleLabel = (id: string) => update({ labels: todo.labels.includes(id) ? todo.labels.filter((l) => l !== id) : [...todo.labels, id] });
  const setDeps = (dependsOn: string[]) => update({ dependsOn });
  const due = todo.due ? dueWords(todo.due, now) : null;
  const duePicker = open === 'due' && <DuePicker due={todo.due ?? null} now={now} onPick={(d) => update({ due: d })} onClose={close} />;
  return (
    <div ref={line} className="ca-todofields" style={{ '--picker-x': `${at}px` } as CSSProperties}>
      {todo.labels
        .flatMap((id) => labels.find((l) => l.id === id) ?? [])
        .map((l) => (
          <LabelChip key={l.id} label={l} remove={() => toggleLabel(l.id)} />
        ))}
      {offer?.labels.map((l) => (
        <LabelChip key={l.id} label={l} suggested title={`Suggested. Click to add “${l.name}”.`} onClick={() => toggleLabel(l.id)} />
      ))}
      {due && (
        <span className="ca-labelpick-anchor">
          <Chip kind="label" className={cx('ca-duenote', todo.status !== 'done' && `is-${due.tone}`)} remove={{ label: 'Remove the due date', title: 'Remove the due date', run: () => update({ due: null }) }}>
            <button type="button" className="ca-duenote-show" aria-expanded={open === 'due'} title={`${due.long}. Click to change it (D).`} onClick={(e) => toggle('due', e.currentTarget)}>
              <Icon name="calendar" size={12} />
              <span>{due.text}</span>
            </button>
          </Chip>
          {duePicker}
        </span>
      )}
      {waitsOnTodos(todo, todos).map((t) => (
        <TodoRef key={t.id} todo={t} says="Waits on" onShow={onShowTodo} onRemove={() => setDeps(depsOf(todo).filter((d) => d !== t.id))} />
      ))}
      {todo.waiting && (
        <Chip
          kind="label"
          className="ca-waitnote"
          title={`Marked as waiting${todo.waiting.since > 0 ? ` ${ago(todo.waiting.since, now)} ago` : ''}. It stays under Waiting until you say it’s ready, start it, or finish it.`}
          remove={{ label: 'Stop waiting', title: 'Stop waiting', run: () => update({ waiting: null }) }}
        >
          <Icon name="hourglass" size={12} />
          <span className="ca-waitnote-text">{todo.waiting.note ? `Waiting for ${todo.waiting.note}` : 'Marked as waiting'}</span>
        </Chip>
      )}
      {offer?.dependsOn.map((t) => (
        <Chip key={t.id} kind="label" className="ca-suggestchip" title={`Suggested: it may need “${t.title || 'Untitled'}” done first. Click to wait on it.`} act={() => setDeps([...depsOf(todo), t.id])}>
          <Icon name="sparkles" size={11} />
          <span className="ca-waitnote-text">Waits on {middleTruncate(t.title || 'Untitled', 40)}?</span>
        </Chip>
      ))}
      {dependents(todo, todos).map((t) => (
        <TodoRef key={t.id} todo={t} says="Needed by" onShow={onShowTodo} />
      ))}
      <span className="ca-labelpick-anchor ca-todoadd-chip">
        <AddChip icon="plus" label="Add" title={due ? 'Add a label, or what it waits on' : 'Add a label, a due date, or what it waits on'} open={open != null && !(open === 'due' && due)} onToggle={(e) => toggle('menu', e.currentTarget)} />
        {open === 'menu' && <AddMenu due={!!due} onPick={setOpen} onClose={close} />}
        {!due && duePicker}
        {open === 'label' && (
          <LabelPicker
            labels={labels}
            chosen={todo.labels}
            onToggle={toggleLabel}
            onCreate={(name) => {
              const label: Label = { id: newId('l'), name, color: nextColor(labels) };
              onRun({ op: 'labels', labels: [...labels, label] });
              update({ labels: [...todo.labels, label.id] });
            }}
            onRename={(id, name) => onRun({ op: 'labels', labels: labels.map((l) => (l.id === id ? { ...l, name } : l)) })}
            onMenu={onLabelMenu}
            onClose={close}
          />
        )}
        {open === 'wait' && <WaitPicker todo={todo} todos={todos} onPick={(id) => setDeps([...depsOf(todo), id])} onWaitFor={(note) => update({ waiting: { note, since: 0 } })} onClose={close} />}
      </span>
      {children}
    </div>
  );
}
