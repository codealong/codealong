// A linked session or thread keeps its own composer beside the conversation.
// Team administration is a dialog, independent of both panes.
import { locationOf, online, people, pending, person, personId, threadsOf, topicKey, topicLabel } from '../team';
import type { TeamMessage } from '../types';
import { ListBar } from './ListBar';
import { Button, Icon } from './primitives';
import { Face, ProjectTag, type RoomProps } from './ProjectTeam';
import { useSaysProject } from './RowEnd';
import { QueueStrip } from './SessionPanel';
import { paneHead, PaneMeta, paneTitle, saveButton } from './TeamPane';
import { TopicMark } from './TeamRows';
import { TeamThread } from './TeamThread';
import { useEscape } from './useDismiss';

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
  const group = message ? groups.byId.get(message) : undefined;
  const thread = typeof to !== 'string' && group && topicKey(locationOf(v, group.root)) === topicKey(to) &&
    (props.place.thread || message !== group.root.id) ? group : undefined;
  const side = detail || thread;
  const close = () => detail ? props.detail() : open(to);
  useEscape(close, !!side && !props.covered);
  if (typeof to === 'string') return null;
  const room: Room = { ...props, groups, reply };
  const shown = detail ?? to;
  const threaded = child || (!detail && thread || undefined);
  // The message the panel was opened at, a reply in the thread as well as its first.
  const at = child ? child.root.id : threaded && message;
  return <div className="ca-team-layout">
    <div className="ca-team-main">
      <Heading {...room} />
      <TeamThread key={topicKey(to)} {...room} topic={to} focus={group?.root.id ?? message} />
    </div>
    {side && <aside className="ca-team-detail" aria-label={paneTitle(v, shown, threaded)}>
      <QueueStrip of="this conversation" back={child ? { label: topicLabel(v, shown), onBack: () => props.detail(detail) } : undefined}
        buttons={at ? [saveButton(props, at)] : []} hotkeys={{ onClose: close, next: false }} head={paneHead(props, shown, threaded)} />
      <PaneMeta room={props} thread={threaded} />
      {detail ? <>
          <div className="ca-team-context" hidden={!!child}><TeamThread key={'work' + topicKey(detail)} {...room} topic={detail} /></div>
          {child && <TeamThread key={'thread' + child.root.id} {...room} topic={detail} thread={child} />}
        </> :
        thread && <TeamThread key={'thread' + thread.root.id} {...room} topic={to} thread={thread} focus={message} />}
    </aside>}
  </div>;
}

/** The bar over a conversation, as over every list: what it is and who's in it, then its tools. */
function Heading({view: v, project, place: { to }, pick, settings, back, open}: Room) {
  const saysProject = useSaysProject();
  if (typeof to === 'string') return null;
  const members = people(v).length;
  const dm = to.kind === 'direct' && to.to;
  const status = !v.online ? v.replicated ? 'Offline · Saved here' : 'Offline · Messages will wait' :
    dm ? online(v, dm) ? 'Online' : 'Offline' : null;
  return <ListBar>
    <Button size="sm" variant="ghost" icon="chevron-left" aria-label="Back to list" title="Back to list" onClick={back} />
    <div className="ca-team-heading">
      {dm ? <Face view={v} id={dm} presence /> : <span className="ca-teamrow-mark"><TopicMark room={{ view: v }} topic={to} /></span>}
      <h2>{topicLabel(v, to).replace(/^#/, '')}</h2>
      {status && <span>{status}</span>}
      {dm ? <span className="ca-team-private"><Icon name="lock" size={12} />Only you and {person(v, dm)}</span> :
        <button type="button" className="ca-team-count" title="Show members" onClick={() => settings()}>{members} {members === 1 ? 'person' : 'people'}</button>}
      {saysProject && <ProjectTag project={project} />}
    </div>
    {dm && v.active.map(({member, presence: {looking}}) =>
      personId(v, member) === dm && looking && looking.kind !== 'direct' &&
      <Button key={member} size="sm" variant="ghost" icon="arrow-up-right" title={'Follow to ' + topicLabel(v, looking)} onClick={() => open(looking)}>Follow</Button>)}
    <Button className="ca-team-search ca-team-end" size="sm" variant="ghost" icon="search" title="Search messages" aria-label="Search messages" onClick={() => pick('search')} />
    <Button size="sm" variant="ghost" icon="settings" title="Team settings" aria-label="Team settings" onClick={() => settings()}>{pending(v) || null}</Button>
    <Button className="ca-listbar-add" size="sm" variant="ghost" icon="plus" title="New message" aria-label="New message" onClick={() => pick('compose')}>New message</Button>
  </ListBar>;
}
