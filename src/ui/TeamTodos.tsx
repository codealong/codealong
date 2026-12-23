// Personal todos and the session actions on them stay in TodoView. Here each
// change targets one room, one todo and the version of the field on screen.
import { useRef, useState } from 'react';
import { mentioned, mentionPeople } from '../teamMentions';
import { useTeamMentions } from './TeamMentions';
import { ago, agoPhrase } from '../format';
import { assigneeChoices, people, person, personId } from '../team';
import type { TeamTodo, TeamTodoStatus, TeamView } from '../types';
import { Face, ProjectTag, TodoScope, type RoomProps } from './ProjectTeam';
import { ListBar, ListTitle } from './ListBar';
import { PanelHead } from './PanelHead';
import { Button, CheckBox, cx, Icon, Row, SectionHeader, Seg, Select } from './primitives';

interface Entry { room: RoomProps; todo: TeamTodo; key: string }
const keyOf = (room: RoomProps, id: string) => JSON.stringify([room.view.room, id]);
const statuses: {id: TeamTodoStatus; label: string}[] = [
  {id: 'todo', label: 'Todo'}, {id: 'inProgress', label: 'In progress'}, {id: 'done', label: 'Done'},
];
type People = ReturnType<typeof assigneeChoices>;

function byAssignee(entries: Entry[], options: People) {
  const sections = new Map<string, {label: string; rows: Entry[]}>();
  const owners = new Map<string, string>();
  for (const [key, member] of options) {
    sections.set(key, {label: member.label, rows: []});
    for (const [room, token] of member.assignees) owners.set(JSON.stringify([room, token]), key);
  }
  sections.set('free', {label: 'Unassigned', rows: []});
  sections.set('missing', {label: 'Needs reassignment', rows: []});
  sections.set('done', {label: 'Done', rows: []});
  for (const entry of entries) {
    const {room, todo} = entry;
    const key = todo.status === 'done' ? 'done' : todo.assignee ? owners.get(keyOf(room, todo.assignee)) ?? 'missing' : 'free';
    sections.get(key)!.rows.push(entry);
  }
  return [...sections];
}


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
      {todo.status === 'inProgress' && <span className="ca-plan-state is-started">In progress</span>}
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
function AddTodo({rooms, single, suggested, pick}: {
  rooms: RoomProps[]; single: boolean; suggested?: Map<string, string>; pick: (key: string, matches: boolean) => void;
}) {
  const input = useRef<HTMLInputElement>(null);
  const [assigned, setAssigned] = useState<string>();
  const [target, setTarget] = useState('');
  const [title, setTitle] = useState('');
  const destination = target || (single ? rooms[0]?.view.room : '');
  const room = rooms.find((r) => r.view.room === destination);
  const mentions = useTeamMentions(room?.view, title, setTitle);
  const members = room ? people(room.view).filter((m) => room.view.todoPeople?.[m.id]) : [];
  const suggestion = suggested?.get(destination);
  const assignee = assigned ?? suggestion ?? '';
  const stale = !!assignee && !members.some((m) => room?.view.todoPeople?.[m.id] === assignee);
  const disabled = !room || room.busy || !title.trim() || stale;
  return <form className="ca-joint-add" onSubmit={async (e) => {
    e.preventDefault();
    if (disabled) return;
    // Keep focus in the composer while adding several. Read-only
    // preserves focus through the save and prevents losing a second edit.
    input.current?.focus();
    const id = await room.change({kind: 'todo', id: null, mention: mentions.ids, edit: {kind: 'create', title: title.trim(), assignee: assignee || undefined}});
    if (id) { setTitle(''); setAssigned(undefined); pick(keyOf(room, id), suggested ? assignee === suggestion : !assignee); }
  }}>
    <Icon name="plus" size={15} />
    <input ref={input} onSelect={mentions.onSelect} onKeyDown={mentions.onKeyDown} onBlur={mentions.close} aria-label="New team todo" placeholder="New team todo" maxLength={240} value={title} readOnly={room?.busy}
      onChange={(e) => { setTitle(e.target.value);
        if (destination) { setTarget(destination); setAssigned(assignee); } }} />
    <Select label="Add to project" disabled={room?.busy} value={room?.view.room ?? ''} onPick={(r) => { setTarget(r); setAssigned(undefined); }} options={[
      {id: '', label: 'Choose project', disabled: true}, ...rooms.map((r) => ({id: r.view.room, label: r.project})),
    ]} />
    {room && <Select label="Assign new todo" disabled={room.busy} value={assignee} onPick={(a) => { setTarget(destination); setAssigned(a); }} options={[
      {id: '', label: 'Unassigned'}, ...stale ? [{id: assignee, label: 'Choose again', disabled: true}] : [],
      ...members.map((m) => ({id: room.view.todoPeople![m.id], label: m.name})),
    ]} />}
    <Button type="submit" size="sm" disabled={disabled}>Add</Button>
    {mentions.menu}
    {!!mentions.ids.length && <span className="ca-mention-note">Mentions will post this title in #general.</span>}
  </form>;
}

/** A field of a team todo, its words until they're pressed and then a form. The title's words are in
 *  the head over it (`Details`), so there it's only the form, which `close` puts away. */
function TextField({entry: {room, todo}, field, close}: {entry: Entry; field: 'title' | 'description'; close?: () => void}) {
  const after = todo.versions[field] ?? todo.id;
  const [draft, setDraft] = useState<{value: string; after: string} | undefined>(close && {value: todo[field], after});
  const end = () => { setDraft(undefined); close?.(); };
  const title = field === 'title';
  const mentions = useTeamMentions(room.view, draft?.value ?? '', (value) => draft && setDraft({...draft, value}));
  if (!draft) return <button type="button" className="ca-joint-text"
    aria-label="Edit team todo description"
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
    if (result !== false) end();
  }}>
    {title ? <input autoFocus {...handlers} aria-label="Todo title" maxLength={240} value={value} disabled={room.busy} onChange={(e) => change(e.target.value)} /> :
      <textarea autoFocus {...handlers} aria-label="Todo description" rows={5} value={value} disabled={room.busy} onChange={(e) => change(e.target.value)} />}
    {mentions.menu}
    {!!notify.length && <span className="ca-mention-note">New mentions will post this {field} in #general.</span>}
    {stale && <div role="alert">Someone edited this field. The latest value is “{todo[field]}”.
      <Button size="sm" onClick={() => setDraft({after, value})}>Keep my edit</Button></div>}
    <div className="ca-team-line">
      <Button size="sm" variant="primary" type="submit" disabled={room.busy || stale || title && !value.trim()}>Save</Button>
      <Button size="sm" variant="ghost" disabled={room.busy} onClick={end}>Cancel</Button>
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
    <Select label="Assign team todo" value={todo.assignee ?? ''} disabled={room.busy} onPick={(a) => assign(a || null)} options={[
      {id: '', label: 'Unassigned'}, ...todo.assignee && !owner ? [{id: todo.assignee, label: 'Needs reassignment', disabled: true}] : [],
      ...members.map((m) => ({id: v.todoPeople![m.id], label: m.name})),
    ]} />
    {mine && mine !== todo.assignee && <Button disabled={room.busy} size="sm" onClick={() => assign(mine)}>Assign to me</Button>}
    {!members.length && <span>Waiting for team identities</span>}
  </div>;
}

function Details({entry, close, select}: {entry: Entry; close: () => void; select: () => void}) {
  const {room, todo} = entry;
  const [renaming, setRenaming] = useState(false);
  const queued = [todo.id, ...Object.values(todo.versions)].some((id) => room.view.queued.includes(id));
  // Pin the initial automatic selection when editing it. A newer task can
  // otherwise replace this form on the next sync before the user saves.
  return <section className="ca-joint-details" onFocusCapture={select}>
    <PanelHead of="this team todo" back={{label: 'Team todos', onBack: close}}
      name={<h3 title={`${todo.title}\nClick to change it`}><button type="button" aria-label="Edit team todo title" onClick={() => setRenaming(true)}>{todo.title}</button></h3>}
      actions={[{label: 'Team settings', headIcon: 'settings', title: 'Team settings', run: () => room.settings()}]} />
    <div className="ca-joint-content">
      <div>
        {renaming && <TextField entry={entry} field="title" close={() => setRenaming(false)} />}
        <span className="ca-joint-meta"><ProjectTag project={room.project} /> · {queued ? 'Waiting for host' : room.view.online ? 'Shared with team' : 'Offline · Saved here'} · Added by {person(room.view, todo.author)} {agoPhrase(todo.at, Date.now())}</span>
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

// These optional summaries have no team todo id and cannot be edited. Folded until opened, as
// a section of todos folds.
function Summaries({rooms, filter, folded, fold}: {rooms: RoomProps[]; filter?: Map<string, string>; folded: boolean; fold: () => void}) {
  const rows = rooms.flatMap(({view, project}) => [...view.active, ...(view.cached ?? [])].flatMap(({member, feed}) => {
    if (filter && filter.get(view.room) !== view.todoPeople?.[personId(view, member)]) return [];
    return feed.todos.map((task) => <Row className="ca-team-row" key={JSON.stringify([view.room, member, task.id])}>
      <span>{task.done ? 'Done' : 'Open'} · {task.title}</span><ProjectTag project={project} />{person(view, member)}
    </Row>);
  }));
  return rows.length ? <section className="ca-joint-summaries">
    <SectionHeader label="Shared personal todos" count={rows.length} hint="Read only" folded={folded} onToggle={fold} />
    {!folded && rows}
  </section> : null;
}

export function TeamTodos({rooms, all, mask, setMask}: {
  rooms: RoomProps[]; all: boolean; mask: string; setMask: (project: string) => void;
}) {
  const [picked, pick] = useState('');
  const [filter, setFilter] = useState('');
  // Sections folded by hand; the teammates' own todos start folded.
  const [folded, setFolded] = useState<ReadonlySet<string>>(() => new Set(['summaries']));
  const fold = (key: string) => setFolded((f) => { const next = new Set(f); if (!next.delete(key)) next.add(key); return next; });
  const scope = rooms.filter((r) => !all || !mask || r.project === mask);
  const options = assigneeChoices(scope);
  const selectedPerson = options.get(filter);
  const free = filter === 'free';
  const visible = scope.filter((r) => !selectedPerson || selectedPerson.assignees.has(r.view.room));
  const entries = visible.flatMap((room) => (room.view.todos ?? []).filter((todo) => free ? !todo.assignee : !selectedPerson || todo.assignee === selectedPerson.assignees.get(room.view.room)).map((todo) => ({room, todo, key: keyOf(room, todo.id)})))
    .sort((a, b) => b.todo.at - a.todo.at);
  const sections = byAssignee(entries, options);
  const selected = entries.find((e) => e.key === picked);
  const current = selected ?? entries.find((e) => e.todo.status !== 'done') ?? entries[0];
  return <div className={cx('ca-joint', !!selected && 'has-selection')}>
    <section className="ca-joint-list">
      <ListBar>
        <ListTitle count={entries.filter((e) => e.todo.status !== 'done').length}>Todo</ListTitle>
        <Select className="ca-team-filter" label="Filter by assignee" value={selectedPerson || free ? filter : ''} onPick={(f) => {pick(''); setFilter(f);}} options={[
          {id: '', label: 'Everyone'}, {id: 'free', label: 'Unassigned'},
          ...[...options].map(([key, member]) => ({id: key, label: member.label + (scope.length > 1 && key !== 'me' ? ' · ' + member.projects.join(', ') : '')})),
        ]} />
        {all && <Select className="ca-team-filter" label="Filter team todos by project" value={mask} onPick={(p) => {pick(''); setFilter(''); setMask(p);}} options={[
          {id: '', label: 'All projects'}, ...!visible.length ? [{id: mask, label: mask}] : [], ...rooms.map((r) => ({id: r.project, label: r.project})),
        ]} />}
        <TodoScope shared />
      </ListBar>
      <AddTodo key={mask} rooms={scope} single={!all || !!mask} suggested={selectedPerson?.assignees} pick={(key, matches) => {if (!matches) setFilter(''); pick(key);}} />
      <div className="ca-joint-rows">
        {sections.map(([key, {label, rows}]) => rows.length > 0 && <section key={key}>
          <SectionHeader label={label} count={rows.length} folded={folded.has(key)} onToggle={() => fold(key)} />
          {!folded.has(key) && rows.map((entry) => <Item key={entry.key} entry={entry} selected={current === entry}
            project={all && !mask} pick={() => pick(entry.key)} />)}
        </section>)}
        {!free && <Summaries rooms={visible} filter={selectedPerson?.assignees} folded={folded.has('summaries')} fold={() => fold('summaries')} />}
        {!entries.length && <p className="ca-team-empty">{visible.length ? 'No team todos yet.' : 'This team is unavailable.'}</p>}
      </div>
      <p>Everyone on the project team can edit these todos. Personal todos stay separate.</p>
    </section>
    {current && <Details key={current.key} entry={current} select={() => pick(current.key)} close={() => pick('')} />}
  </div>;
}
