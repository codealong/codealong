// Personal todos and the session actions on them stay in TodoView. Here each
// change targets one room, one todo and the version of the field on screen.
import { useRef, useState } from 'react';
import { mentioned, mentionPeople } from '../teamMentions';
import { useTeamMentions } from './TeamMentions';
import { ago } from '../format';
import { people, person, personId, planningPeople } from '../team';
import type { TeamTodo, TeamTodoStatus, TeamView } from '../types';
import { Face, ProjectTag, TodoScope, type RoomProps } from './ProjectTeam';
import { Button, CheckBox, cx, Icon, Row, Seg } from './primitives';

interface Entry { room: RoomProps; todo: TeamTodo; key: string }
const keyOf = (room: RoomProps, id: string) => JSON.stringify([room.view.room, id]);
const statuses: {id: TeamTodoStatus; label: string}[] = [
  {id: 'todo', label: 'Todo'}, {id: 'inProgress', label: 'In progress'}, {id: 'done', label: 'Done'},
];
const groups = [statuses[1], {...statuses[0], label: 'Ready'}, statuses[2]];

function personFor(view: TeamView, todo: TeamTodo) {
  if (!todo.assignee) return undefined;
  return people(view).find((m) => view.todoPeople?.[m.id] === todo.assignee);
}

function statusChange({room, todo}: Entry, status: TeamTodoStatus) {
  return room.change({kind: 'todo', id: todo.id, edit: {kind: 'status', status, after: todo.versions.status ?? todo.id}});
}

function Item({entry, selected, project, pick}: {entry: Entry; selected: boolean; project: boolean; pick: () => void}) {
  const {room, todo} = entry;
  const owner = personFor(room.view, todo);
  const done = todo.status === 'done';
  return <Row className={cx('ca-joint-item', selected && 'is-current', done && 'is-done')}>
    <label title={done ? 'Reopen' : 'Mark done'}>
      <CheckBox checked={done} disabled={room.busy} onChange={(checked) => void statusChange(entry, checked ? 'done' : 'todo')} />
      <span className="ca-joint-hidden">{done ? 'Reopen' : 'Complete'} {todo.title}</span>
    </label>
    <button type="button" title={todo.title} aria-pressed={selected} onClick={pick}>
      <strong>{todo.title}</strong>
      {project && <ProjectTag project={room.project} />}
      {owner ? <Face view={room.view} id={owner.id} /> :
        <span className="ca-joint-vacant" title={todo.assignee ? 'Needs reassignment' : 'Unassigned'}>
          <Icon name={todo.assignee ? 'alert' : 'user'} size={15} />
        </span>}
    </button>
  </Row>;
}

// Keep the draft with the destination the user picked. A change in room
// membership, or an earlier response arriving late, cannot redirect it.
function AddTodo({rooms, single, pick}: {rooms: RoomProps[]; single: boolean; pick: (key: string) => void}) {
  const input = useRef<HTMLInputElement>(null);
  const [target, setTarget] = useState('');
  const [title, setTitle] = useState('');
  const destination = target || (single ? rooms[0]?.view.room : '');
  const room = rooms.find((r) => r.view.room === destination);
  const mentions = useTeamMentions(room?.view, title, setTitle);
  const disabled = !room || room.busy || !title.trim();
  return <form className="ca-joint-add" onSubmit={async (e) => {
    e.preventDefault();
    if (disabled) return;
    // Keep focus in the composer during a planning session. Read-only
    // preserves focus through the save and prevents losing a second edit.
    input.current?.focus();
    const id = await room.change({kind: 'todo', id: null, mention: mentions.ids, edit: {kind: 'create', title: title.trim()}});
    if (id) { setTitle(''); pick(keyOf(room, id)); }
  }}>
    <Icon name="plus" size={15} />
    <input ref={input} onSelect={mentions.onSelect} onKeyDown={mentions.onKeyDown} onBlur={mentions.close} aria-label="New team todo" placeholder="New team todo" maxLength={240} value={title} readOnly={room?.busy}
      onChange={(e) => { setTitle(e.target.value); if (destination) setTarget(destination); }} />
    <select aria-label="Add to project" disabled={room?.busy} value={room?.view.room ?? ''} onChange={(e) => setTarget(e.target.value)}>
      <option disabled value="">Choose project</option>
      {rooms.map((r) => <option key={r.view.room} value={r.view.room}>{r.project}</option>)}
    </select>
    <Button type="submit" size="sm" disabled={disabled}>Add</Button>
    {mentions.menu}
    {!!mentions.ids.length && <span className="ca-mention-note">Mentions will post this title in #general.</span>}
  </form>;
}

function TextField({entry: {room, todo}, field}: {entry: Entry; field: 'title' | 'description'}) {
  const [draft, setDraft] = useState<{value: string; after: string}>();
  const after = todo.versions[field] ?? todo.id;
  const title = field === 'title';
  const mentions = useTeamMentions(room.view, draft?.value ?? '', (value) => draft && setDraft({...draft, value}));
  if (!draft) return <button type="button" className={cx('ca-joint-text', title && 'is-title')}
    aria-label={title ? 'Edit team todo title' : 'Edit team todo description'}
    onClick={() => setDraft({value: todo[field], after})}>
    {todo[field] || 'Add a description…'} <Icon name="pencil" size={13} />
  </button>;
  const stale = after !== draft.after;
  const value = draft.value;
  const prior = mentioned(todo[field], mentionPeople(room.view));
  const notify = mentions.ids.filter((id) => !prior.includes(id));
  const handlers = {onSelect: mentions.onSelect, onKeyDown: mentions.onKeyDown, onBlur: mentions.close};
  const change = (text: string) => setDraft({...draft, value: text});
  return <form className="ca-joint-field" onSubmit={async (e) => {
    e.preventDefault();
    if (room.busy || stale || (title && !value.trim())) return;
    const result = await room.change({kind: 'todo', id: todo.id, mention: notify, edit: title
      ? {kind: 'rename', after, title: value}
      : {kind: 'describe', after, description: value}});
    if (result !== false) setDraft(undefined);
  }}>
    {title ? <input autoFocus {...handlers} aria-label="Todo title" maxLength={240} value={value} disabled={room.busy} onChange={(e) => change(e.target.value)} /> :
      <textarea autoFocus {...handlers} aria-label="Todo description" rows={5} value={value} disabled={room.busy} onChange={(e) => change(e.target.value)} />}
    {mentions.menu}
    {!!notify.length && <span className="ca-mention-note">New mentions will post this {field} in #general.</span>}
    {stale && <div role="alert">Someone edited this field. The latest value is “{todo[field]}”.
      <Button size="sm" onClick={() => setDraft({after, value})}>Keep my edit</Button></div>}
    <div className="ca-team-line">
      <Button size="sm" variant="primary" type="submit" disabled={room.busy || stale || title && !value.trim()}>Save</Button>
      <Button size="sm" variant="ghost" disabled={room.busy} onClick={() => setDraft(undefined)}>Cancel</Button>
    </div>
  </form>;
}

function Assignment({room, todo}: Entry) {
  const v = room.view;
  const owner = personFor(v, todo);
  const members = people(v).filter((m) => v.todoPeople?.[m.id]);
  const mine = v.todoPeople?.[personId(v, v.me)];
  const assign = (assignee: string | null) => void room.change({kind: 'todo', id: todo.id,
    edit: {kind: 'assign', after: todo.versions.assignee ?? todo.id, assignee}});
  return <div className="ca-team-line">
    {owner && <Face view={v} id={owner.id} />}
    <select aria-label="Assign team todo" value={todo.assignee ?? ''} disabled={room.busy} onChange={(e) => assign(e.target.value || null)}>
      <option value="">Unassigned</option>
      {todo.assignee && !owner && <option value={todo.assignee} disabled>Needs reassignment</option>}
      {members.map((m) => <option key={m.id} value={v.todoPeople![m.id]}>{m.name}</option>)}
    </select>
    {mine && mine !== todo.assignee && <Button disabled={room.busy} size="sm" onClick={() => assign(mine)}>Assign to me</Button>}
    {!members.length && <span>Waiting for team identities</span>}
  </div>;
}

function Details({entry, close, select}: {entry: Entry; close: () => void; select: () => void}) {
  const {room, todo} = entry;
  const queued = [todo.id, ...Object.values(todo.versions)].some((id) => room.view.queued.includes(id));
  // Pin the initial automatic selection when editing it. A newer task can
  // otherwise replace this form on the next sync before the user saves.
  return <section className="ca-joint-details" onFocusCapture={select}>
    <header className="ca-joint-bar">
      <Button size="sm" variant="ghost" icon="chevron-left" className="ca-joint-back" aria-label="Back to team todos" onClick={close} />
      <ProjectTag project={room.project} />
      <span>{queued ? 'Waiting for host' : room.view.online ? 'Shared with team' : 'Offline · Saved here'}</span>
      <Button className="ca-team-end" size="sm" variant="ghost" icon="settings" aria-label="Team settings" onClick={() => room.settings()} />
    </header>
    <div className="ca-joint-content">
      <div>
        <TextField entry={entry} field="title" />
        <span>Added by {person(room.view, todo.author)} · {ago(todo.at, Date.now())}</span>
      </div>
      <Seg label="Team todo status" options={statuses} value={todo.status} disabled={room.busy} onPick={(s) => void statusChange(entry, s)} />
      <div><div className="ca-label">Assigned to</div><Assignment {...entry} /></div>
      <div><div className="ca-label">Description</div><TextField entry={entry} field="description" /></div>
      <div><div className="ca-label">Activity</div>
        {todo.activity.map((event, i) => <div key={i} className="ca-team-line">
          <Face view={room.view} id={event.author} /><span><strong>{person(room.view, event.author)}</strong> {event.action}</span>
          <time className="ca-team-end" title={new Date(event.at).toLocaleString()}>{ago(event.at, Date.now())}</time>
        </div>)}
      </div>
    </div>
  </section>;
}

// A planning dashboard is a view of this team's list. The counts and
// assignees need no second publication or access to anyone's private dashboards.
function Planning({room, open, assignee}: {room: RoomProps; assignee?: string; open: (todo: TeamTodo) => void}) {
  const {view, project} = room;
  const tasks = (view.todos ?? []).filter((t) => !assignee || t.assignee === assignee);
  const ongoing = tasks.filter((t) => t.status !== 'done');
  const owners = people(view).filter((m) => !assignee || view.todoPeople?.[m.id] === assignee).map((m) => ({name: m.name, id: m.id, tasks: ongoing.filter((t) => personFor(view, t)?.id === m.id)}));
  const free = ongoing.filter((t) => !personFor(view, t));
  const done = tasks.filter((t) => t.status === 'done');
  const started = ongoing.filter((t) => t.status === 'inProgress').length;
  const stats = [['Open', ongoing.length], ['In progress', started], ['Unassigned', free.length], ['Done', done.length]];
  const card = (title: string, items: TeamTodo[], id?: string) => <section className="ca-plan-owner" key={id || 'free'}>
    <header className="ca-team-line">
      {id ? <Face view={view} id={id} /> : <Icon name="user" size={16} />}
      <strong>{title}</strong><span className="ca-team-end">{items.length}</span>
    </header>
    {items.map((todo) => <button type="button" key={todo.id} onClick={() => open(todo)}>
      <span>{todo.title}</span>
      <span className={cx('ca-plan-state', todo.status === 'inProgress' && 'is-started')}>
        {todo.assignee && !id ? 'Needs reassignment' : todo.status === 'inProgress' ? 'In progress' : 'Ready'}
      </span>
    </button>)}
    {!items.length && <p>{id ? 'No open todos' : 'All assigned'}</p>}
  </section>;
  return <section className="ca-plan-project" aria-label={project + ' planning'}>
    <div className="ca-team-line">
      <ProjectTag project={project} />
      <span className="ca-team-end">{done.length} of {tasks.length} done</span>
    </div>
    <div className="ca-plan-progress"><div style={{width: (tasks.length ? done.length / tasks.length * 100 : 0) + '%'}} /></div>
    <div className="ca-plan-stats">
      {stats.map(([label, count]) => <div key={label}><strong>{count}</strong>{label}</div>)}
    </div>
    <div className="ca-plan-owners">
      {!assignee && card('Unassigned', free)}
      {owners.map((m) => card(m.name, m.tasks, m.id))}
    </div>
    {done.length > 0 && <details><summary>Completed · {done.length}</summary>
      {done.map((todo) => <Button variant="ghost" size="sm" key={todo.id} onClick={() => open(todo)}>{todo.title}</Button>)}
    </details>}
  </section>;
}

export function TeamTodos({rooms, all, mask, setMask, planning}: {
  planning: boolean;
  rooms: RoomProps[]; all: boolean; mask: string; setMask: (project: string) => void;
}) {
  const [picked, pick] = useState('');
  const [filter, setFilter] = useState('');
  const scope = rooms.filter((r) => !all || !mask || r.project === mask);
  const options = planningPeople(scope);
  const selectedPerson = options.get(filter);
  const visible = scope.filter((r) => !selectedPerson || selectedPerson.assignees.has(r.view.room));
  const entries = visible.flatMap((room) => (room.view.todos ?? []).filter((todo) => !selectedPerson || todo.assignee === selectedPerson.assignees.get(room.view.room)).map((todo) => ({room, todo, key: keyOf(room, todo.id)})))
    .sort((a, b) => b.todo.at - a.todo.at);
  const sections = groups.map(({id, label}) => ({label, rows: entries.filter((e) => e.todo.status === id)}));
  const selected = entries.find((e) => e.key === picked);
  const current = selected ?? sections.find((s) => s.rows.length)?.rows[0];
  const open = (room: RoomProps, todo: TeamTodo) => {
    pick(keyOf(room, todo.id));
    room.open('todos');
  };
  return <div className={cx('ca-joint', !planning && !!selected && 'has-selection')}>
    <section className="ca-joint-list">
      <header className="ca-joint-bar">
        {planning && <h2>Planning</h2>}
        <Button variant="ghost" size="sm" icon={planning ? 'list-check' : 'chart-bar'}
          onClick={() => rooms[0].open(planning ? 'todos' : 'planning')}>{planning ? 'Todos' : 'Planning'}</Button>
        <select aria-label="Filter by assignee" value={selectedPerson ? filter : ''} onChange={(e) => {pick(''); setFilter(e.target.value);}}>
          <option value="">Everyone</option>
          {[...options].map(([key, member]) => <option key={key} value={key}>
            {member.label}{scope.length > 1 && key !== 'me' && ' · ' + member.projects.join(', ')}
          </option>)}
        </select>
        {all && <select className={cx(planning && 'ca-team-end')} aria-label="Filter team todos by project" value={mask} onChange={(e) => {pick(''); setFilter(''); setMask(e.target.value);}}>
          <option value="">All projects</option>
          {!visible.length && <option value={mask}>{mask}</option>}
          {rooms.map((r) => <option key={r.project} value={r.project}>{r.project}</option>)}
        </select>}
        {!planning && <TodoScope shared />}
      </header>
      <AddTodo key={mask} rooms={scope} single={!all || !!mask} pick={(key) => {setFilter(''); pick(key);}} />
      <div className="ca-joint-rows">
        {planning && visible.map((room) => <Planning key={room.view.room} room={room} assignee={selectedPerson?.assignees.get(room.view.room)} open={(todo) => open(room, todo)} />)}
        {!planning && sections.map(({label, rows}) => rows.length > 0 && <section key={label}>
          <div className="ca-label">{label} · {rows.length}</div>
          {rows.map((entry) => <Item key={entry.key} entry={entry} selected={current === entry}
            project={all && !mask} pick={() => pick(entry.key)} />)}
        </section>)}
        {(!planning || !visible.length) && !entries.length && <p className="ca-team-empty">{visible.length ? 'No team todos yet.' : 'This team is unavailable.'}</p>}
      </div>
      <p>Everyone on the project team can edit these todos. Personal todos stay separate.</p>
    </section>
    {!planning && current && <Details key={current.key} entry={current} select={() => pick(current.key)} close={() => pick('')} />}
  </div>;
}
