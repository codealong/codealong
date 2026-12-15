// The discussion and the agent's record have separate lifetimes. Keep a turn's opaque
// anchor with a comment, never copy its text into the durable log automatically.
import { useEffect, useRef, useState } from 'react';
import { teamPage } from '../api';
import { useLatest } from '../latest';
import { canPost, computers, contact, draftFrom, messagesFor, mine, people, person, sessionOf, topicKey, topicLabel, workOf } from '../team';
import type { PostAction, SharedPage, SharedTurn, TeamMessage, TeamTopic } from '../types';
import type { RoomProps } from './ProjectTeam';
import { Button, CheckBox, cx } from './primitives';

type Props = RoomProps & { topic: TeamTopic; focus?: string };
type SessionTopic = Extract<TeamTopic, {kind: 'session'}>;
const ACTION = { discuss: 'Message', resolve: 'Resolved', suggest: 'Suggestion', handoff: 'Handoff', approve: 'Looks good', changes: 'Changes requested' };

function Conversation({project, topic, name, comment, anchor, messages, jump, setAnchor, fork}: {
  project: string; topic: SessionTopic; name: string; comment: boolean; anchor?: string; messages: TeamMessage[];
  jump: (id: string) => void; setAnchor: (t: SharedTurn) => void; fork: (text: string) => void;
}) {
  const [page, setPage] = useState<SharedPage>();
  const [error, setError] = useState('');
  const [loading, setLoading] = useState(false);
  const [older, setOlder] = useState<SharedPage>();
  const {owner, id} = topic;
  const viewport = useRef<HTMLDivElement>(null);
  const follow = useRef(true);
  const [selected, setSelected] = useState<string[]>([]);
  useEffect(() => {
    let gone = false;
    let timer: ReturnType<typeof setTimeout>;
    async function load() {
      try {
        const latest = await teamPage(project, owner, id, null);
        if (gone) return;
        setPage(latest);
        setError('');
      } catch (e) {
        if (gone) return;
        setPage(undefined);
        setOlder(undefined);
        setError(String(e));
      }
      timer = setTimeout(load, 5000);
    }
    void load();
    return () => { gone = true; clearTimeout(timer); };
  }, [project, owner, id]);
  const turns = [...new Map([...(older?.turns ?? []), ...(page?.turns ?? [])].map((t) => [t.id, t])).values()];
  const before = (older ?? page)?.before;
  useEffect(() => {
    const el = viewport.current;
    if (el && follow.current) el.scrollTop = el.scrollHeight;
  }, [page]);
  return <div className="ca-team-transcript" ref={viewport} onScroll={(e) => {
    const el = e.currentTarget;
    follow.current = el.scrollHeight - el.scrollTop - el.clientHeight < 32;
  }}>
    <h3>Conversation · Read only</h3>
    {error && <p role="alert">{error}</p>}
    {!error && !page && <p>Loading conversation…</p>}
    {before != null && <Button size="sm" disabled={loading} onClick={async () => {
      setLoading(true);
      follow.current = false;
      try {
        const previous = await teamPage(project, owner, id, before);
        setOlder({before: previous.before, turns: [...previous.turns, ...(older?.turns ?? [])]});
      } catch (e) { setError(String(e)); }
      finally { setLoading(false); }
    }}>Earlier turns</Button>}
    {turns.map((t) => {
      const comments = messages.filter((m) => m.post.anchor === t.id);
      return <article key={t.id} id={'ca-team-turn-' + t.id} className={cx(anchor === t.id && 'is-selected')}>
        <div className="ca-team-line">
          <label><CheckBox checked={selected.includes(t.id)} onChange={(on) => setSelected(on ? [...selected, t.id] : selected.filter((id) => id !== t.id))} />
            {t.agent ? 'Agent' : name}</label>
          {comments.length > 0 && <Button variant="ghost" size="sm" onClick={() => jump(comments[0].id)}>{comments.length} in discussion</Button>}
          {comment && <Button variant="ghost" size="sm" onClick={() => setAnchor(t)}>Comment</Button>}
        </div>
        <p>{t.text}</p>
      </article>;
    })}
    {selected.length > 0 && <Button size="sm" onClick={() => fork(turns.filter((t) => selected.includes(t.id))
      .map((t) => (t.agent ? 'Agent' : name) + '\n' + t.text).join('\n\n'))}>Draft a new session from selection</Button>}
  </div>;
}

function Links({ view: v, link, setLink }: Pick<Props, 'view'> & {
  link: TeamTopic | null; setLink: (t: TeamTopic | null) => void;
}) {
  const { trees, pulls } = workOf(v);
  const topics: TeamTopic[] = [
    ...trees.flatMap(({ owner, tree }) => tree.sessions.map((s): TeamTopic => ({kind: 'session', owner, id: s.id}))),
    ...Array.from(pulls.values(), ({repo, pr}): TeamTopic => ({kind: 'pull', repo, number: pr.number})),
    ...v.channels.map((name): TeamTopic => ({kind: 'channel', name})),
  ];
  return <select aria-label="Link to shared work" value={link ? topicKey(link) : ''} onChange={(e) =>
    setLink(topics.find((t) => topicKey(t) === e.target.value) ?? null)}>
    <option value="">Link work</option>
    {Array.from(new Map(topics.map((t) => [topicKey(t), t])).values()).map((t) => <option key={topicKey(t)} value={topicKey(t)}>{topicLabel(v, t)}</option>)}
  </select>;
}

interface Target {
  reply?: TeamMessage;
  turn?: SharedTurn;
}

function Compose({view: v, topic, busy, change, target, setTarget, onType, sent}: Props & {
  target: Target; setTarget: (t: Target) => void; sent: () => void;
}) {
  const [body, setBody] = useState('');
  const box = useRef<HTMLTextAreaElement>(null);
  const [action, setAction] = useState<PostAction>('discuss');
  const [mention, setMention] = useState<string[]>([]);
  const [link, setLink] = useState<TeamTopic | null>(null);
  const {reply, turn} = target;
  const destinations = topic.kind === 'direct' ? computers(v, topic.to) : [];
  const [choice, setRecipient] = useState(destinations.length === 1 ? destinations[0].id : '');
  const recipient = reply ? contact(v, reply) : choice;
  const missing = topic.kind === 'direct' && !destinations.some((d) => d.id === recipient);
  const review = topic.kind === 'session' || topic.kind === 'pull';
  const typing = new Set(v.active.filter((a) => !mine(v, a.member) && a.presence.typing &&
    a.presence.looking && topicKey(a.presence.looking) === topicKey(topic)).map((a) => person(v, a.member)));
  if (!canPost(v, topic)) return <p className="ca-team-callout">Read only. {review && 'Ask the host for comment access.'}</p>;
  return <form className="ca-team-compose" onSubmit={async (e) => {
    e.preventDefault();
    if (busy || missing || !body.trim()) return;
    box.current?.focus();
    const post = {topic, action, body: body.trim(), mention, link, reply: reply?.id ?? null, anchor: turn?.id ?? reply?.post.anchor ?? null};
    const result = topic.kind === 'direct'
      ? await change({kind: 'direct', person: topic.to, post: {...post, topic: {kind: 'direct', to: recipient ?? ''}}})
      : await change({kind: 'post', post});
    if (result !== false) {
      setBody(''); setMention([]); setLink(null); setAction('discuss'); setTarget({}); sent();
    }
  }}>
    {typing.size > 0 && <span>{[...typing].join(', ')} typing…</span>}
    {(destinations.length > 1 || missing) && <label>Send only to
      <select aria-label="Recipient computer" disabled={!!reply} value={missing ? '' : recipient} onChange={(e) => setRecipient(e.target.value)}>
        {missing && <option disabled value="">Choose a computer</option>}
        {destinations.map((m) => <option key={m.id} value={m.id}>
          {m.name} · {v.active.some((a) => a.member === m.id) ? 'Online' : 'Offline'}
        </option>)}
      </select>
    </label>}
    {(reply || turn) && <div className="ca-team-line"><span>{reply ? 'Reply to ' + person(v, reply.author) + ' · ' + reply.post.body : 'On turn · ' + turn?.text}</span>
      <Button size="sm" icon="x" aria-label="Cancel reply" onClick={() => setTarget({})} /></div>}
    {mention.length > 0 && <div className="ca-team-line">{mention.map((id) => <Button size="sm" key={id}
      onClick={() => setMention(mention.filter((m) => m !== id))}>@{person(v, id)} ×</Button>)}</div>}
    <textarea ref={box} aria-label="Message teammates" rows={2} readOnly={busy} value={body} onChange={(e) => { setBody(e.target.value); onType(); }}
      placeholder={topic.kind === 'direct' ? 'Private message to ' + person(v, topic.to) : 'Message the team · Never sent to an agent'} />
    <div className="ca-team-line">
      {review && <select aria-label="Message type" value={action} onChange={(e) => setAction(e.target.value as PostAction)}>
        <option value="discuss">Comment</option><option value="suggest">Suggestion</option><option value="handoff">Handoff</option>
        <option value="approve">Looks good</option><option value="changes">Request changes</option>
      </select>}
      {topic.kind !== 'direct' && <select aria-label="Mention" value="" onChange={(e) => setMention([...mention, e.target.value])}>
        <option value="" disabled>@ Mention</option>
        {people(v).filter((m) => !mine(v, m.id) && !mention.includes(m.id)).map((m) => <option key={m.id} value={m.id}>{m.name}</option>)}
      </select>}
      <Links view={v} link={link} setLink={setLink} />
      <Button size="sm" variant="primary" type="submit" disabled={busy || missing || !body.trim()}>Send</Button>
    </div>
  </form>;
}

function jump(id: string) {
  document.getElementById('ca-team-msg-' + id)?.scrollIntoView({block: 'center'});
}

export function TeamThread(props: Props) {
  const { view: v, topic, project, open, focus, busy, change, draft, botSessions } = props;
  const [target, setTarget] = useState<Target>({});
  const [picked, setPicked] = useState<string[]>([]);
  const messages = messagesFor(v, topic);
  const ids = new Set(v.unread);
  const unread = messages.filter((m) => ids.has(m.id)).map((m) => m.id);
  const unseen = useLatest(unread);
  const update = useLatest(change);
  const feed = useRef<HTMLDivElement>(null);
  const follow = useRef(!focus);
  const session = topic.kind === 'session' && sessionOf(v, topic);
  const localKey = topic.kind === 'session' && topic.owner === v.me ? v.localKeys[topic.id] : undefined;
  const resolved = new Set(messages.filter((m) => m.post.action === 'resolve').map((m) => m.post.reply));
  const byId = new Map(messages.map((m) => [m.id, m]));
  useEffect(() => {
    if (focus) jump(focus);
  }, [focus]);
  useEffect(() => {
    const el = feed.current;
    if (el && follow.current) el.scrollTop = el.scrollHeight;
  }, [messages.length]);
  useEffect(() => {
    if (!unseen.current.length) return;
    const mark = () => {
      if (!document.hidden && unseen.current.length) void update.current({kind: 'seen', ids: unseen.current});
    };
    mark();
    document.addEventListener('visibilitychange', mark);
    return () => document.removeEventListener('visibilitychange', mark);
  }, [unread.length, unseen, update]);

  function resolve(m: TeamMessage) {
    const post = {topic, body: 'Resolved', action: 'resolve' as const, reply: m.id, anchor: m.post.anchor, mention: [], link: null};
    if (topic.kind === 'direct') {
      const to = contact(v, m);
      if (to) void change({kind: 'direct', person: topic.to, post: {...post, topic: {kind: 'direct', to}}});
    } else void change({kind: 'post', post});
  }
  const quote = () => draftFrom(v, messages.filter((m) => picked.includes(m.id)));
  return <section className="ca-team-thread">
    <div className="ca-team-line"><h2>{topicLabel(v, topic)}</h2>
      {topic.kind === 'direct' ? 'Private' : 'Project discussion'}
    </div>
    {topic.kind === 'session' && session && session.conversation &&
      <Conversation project={project} topic={topic} name={person(v, topic.owner)} comment={canPost(v, topic)}
        anchor={target.turn?.id} messages={messages} jump={jump} setAnchor={(turn) => setTarget({turn})}
        fork={(text) => draft(null, 'Selected turns from ' + topicLabel(v, topic) + '\n\n' + text)} />}
    {topic.kind === 'session' && (!session || !session.conversation) && <p>{session && v.cached?.some((a) => a.member === topic.owner)
      ? person(v, topic.owner) + ' shared this from a computer that is offline. Only saved activity and discussion are available.'
      : session ? 'Conversation text is private.' : 'Session offline or no longer shared.'}</p>}
    {topic.kind === 'pull' && <p>Feedback stays here. It does not submit a review on GitHub.</p>}
    <div className="ca-team-messages" ref={feed} onScroll={(e) => {
      const el = e.currentTarget;
      follow.current = el.scrollHeight - el.scrollTop - el.clientHeight < 32;
    }}>
      {!messages.length && <p>Start the discussion here.</p>}
      {messages.map((m) => {
        const {post: p, id} = m;
        const reply = p.reply && byId.get(p.reply);
        const own = mine(v, m.author);
        const via = topic.kind === 'direct' && computers(v, topic.to).length > 1 &&
          v.members.find((d) => d.id === contact(v, m));
        return <article className={cx(p.reply && 'is-reply', (id === focus || picked.includes(id)) && 'is-selected')} key={id} id={'ca-team-msg-' + id}>
          <div className="ca-team-line">
            <label><CheckBox checked={picked.includes(id)} onChange={(on) => setPicked(on ? [...picked, id] : picked.filter((x) => x !== id))} />
              {person(v, m.author)}{own && ' (you)'}</label>
            {via && <span>{own ? 'To ' : 'From '}{via.name}</span>}
            {p.action !== 'discuss' && <strong>{ACTION[p.action]}</strong>}
            {resolved.has(id) && 'Resolved'}
            <span>{v.queued.includes(id) ? 'Queued' : new Date(m.at).toLocaleString()}</span>
          </div>
          {reply && <Button size="sm" variant="ghost" onClick={() => jump(reply.id)}>↳ {person(v, reply.author)} · {reply.post.body}</Button>}
          {p.anchor && <Button size="sm" variant="ghost" onClick={() => {
            const el = document.getElementById('ca-team-turn-' + p.anchor);
            if (el) el.scrollIntoView({block: 'center'});
          }}>On a turn · {p.anchor.slice(0, 6)}</Button>}
          <p>{p.mention.map((k) => <strong key={k}>@{person(v, k)} </strong>)}{p.body}</p>
          {p.link && p.link.kind !== 'direct' && <Button size="sm" onClick={() => open(p.link!)}>{topicLabel(v, p.link)}</Button>}
          {canPost(v, topic) && p.action !== 'resolve' && <div className="ca-team-line">
            <Button variant="ghost" size="sm" onClick={() => setTarget({reply: m})}>Reply</Button>
            {!p.reply && !resolved.has(id) && <Button variant="ghost" size="sm" disabled={busy} onClick={() => resolve(m)}>Resolve</Button>}
          </div>}
        </article>;
      })}
    </div>
    {picked.length > 0 && <div className="ca-team-line">{picked.length} selected
      {localKey && <Button size="sm" onClick={() => draft(localKey, quote())}>Draft for agent</Button>}
      <Button size="sm" onClick={() => draft(null, quote())}>Draft new session</Button>
      {botSessions.length > 0 && <select aria-label="Draft for a local bot" value="" onChange={(e) => draft(e.target.value, quote())}>
        <option value="" disabled>Draft for bot</option>
        {botSessions.map((b) => <option key={b.key} value={b.key}>{b.name}</option>)}
      </select>}
      <Button size="sm" variant="ghost" onClick={() => setPicked([])}>Clear</Button>
    </div>}
    <Compose {...props} target={target} setTarget={setTarget} sent={() => {
      follow.current = true;
      if (feed.current) feed.current.scrollTop = feed.current.scrollHeight;
    }} />
  </section>;
}
