// A linked session or thread keeps its own composer beside the conversation.
// Team administration is a dialog, independent of both panes.
import { locationOf, online, people, pending, personId, threadsOf, topicKey, topicLabel } from '../team';
import type { TeamMessage } from '../types';
import { Button, Icon } from './primitives';
import { Face, ProjectTag, type RoomProps } from './ProjectTeam';
import { TeamThread } from './TeamThread';

export type Room = RoomProps & {
  groups: ReturnType<typeof threadsOf>;
  reply: (m: TeamMessage) => void;
};

export function TeamRoom(props: RoomProps) {
  const { view: v, place: { to, message, detail }, open } = props;
  const groups = threadsOf(v);
  const child = props.place.sideReply && groups.byId.get(props.place.sideReply);
  const reply = (m: TeamMessage) => {
    const topic = locationOf(v, m);
    if (detail && topicKey(topic) === topicKey(detail)) props.detail(detail, m.id);
    else open(topic, m.id, true);
  };
  if (typeof to === 'string') return null;
  const room: Room = { ...props, groups, reply };
  const group = message ? groups.byId.get(message) : undefined;
  const thread = group && topicKey(locationOf(v, group.root)) === topicKey(to) &&
    (props.place.thread || message !== group.root.id) ? group : undefined;
  const side = detail || thread;
  const close = () => child ? props.detail(detail) : detail ? props.detail() : open(to);
  return <div className="ca-team-layout">
    <div className="ca-team-main">
      <Heading {...room} />
      <TeamThread key={topicKey(to)} {...room} topic={to} focus={group?.root.id ?? message} />
    </div>
    {side && <aside className="ca-team-detail">
      <header className="ca-team-head">
        <ProjectTag project={props.project} />
        <h2>{detail && !child ? topicLabel(v, detail) : 'Thread'}</h2>
        {!detail && <span>{topicLabel(v, to)}</span>}
        <Button className="ca-team-end" size="sm" variant="ghost" icon="x" title="Close panel" aria-label="Close panel" onClick={close} />
      </header>
      {detail ? <>
          <div className="ca-team-context" hidden={!!child}><TeamThread key={'work' + topicKey(detail)} {...room} topic={detail} /></div>
          {child && <TeamThread key={'thread' + child.root.id} {...room} topic={detail} thread={child} />}
        </> :
        thread && <TeamThread key={'thread' + thread.root.id} {...room} topic={to} thread={thread} focus={message} />}
    </aside>}
  </div>;
}

function Heading({view: v, project, place: { to }, pick, settings, back, open}: Room) {
  if (typeof to === 'string') return null;
  const members = people(v);
  const dm = to.kind === 'direct' && to.to;
  const status = !v.online ? v.replicated ? 'Offline · Saved here' : 'Offline · Messages will wait' :
    dm ? online(v, dm) ? 'Online' : 'Offline' : null;
  return <header className="ca-team-head">
    <Button size="sm" variant="ghost" icon="chevron-left" aria-label="Back to list" title="Back to list" onClick={back} />
    <ProjectTag project={project} /><span>/</span>
    {dm && <Face view={v} id={dm} presence />}
    <h2>{topicLabel(v, to)}</h2>
    {status && <span>{status}</span>}
    {dm && v.active.map(({member, presence: {looking}}) =>
      personId(v, member) === dm && looking && looking.kind !== 'direct' &&
      <Button key={member} size="sm" variant="ghost" icon="arrow-up-right" title={'Follow to ' + topicLabel(v, looking)} onClick={() => open(looking)}>Follow</Button>)}
    {dm ? <Icon name="lock" size={14} /> : <button type="button" className="ca-team-faces" aria-label="Show members" onClick={() => settings()}>
      {members.slice(0, 3).map((m) => <Face key={m.id} view={v} id={m.id} />)}<strong>{members.length}</strong>
    </button>}
    <Button className="ca-team-search" size="sm" variant="ghost" icon="search" title="Search messages" aria-label="Search messages" onClick={() => pick('search')} />
    <Button size="sm" variant="ghost" icon="pencil" title="New message" aria-label="New message" onClick={() => pick('compose')} />
    <Button size="sm" variant="ghost" icon="settings" title="Team settings" aria-label="Team settings" onClick={() => settings()}>{pending(v) || null}</Button>
  </header>;
}
