// The discussion and the agent's record have separate lifetimes. Keep a turn's opaque
// anchor with a comment, never copy its text into the durable log automatically.
import { useEffect, useRef, useState, useSyncExternalStore } from 'react';
import { MentionText, useTeamMentions } from './TeamMentions';
import { teamPage } from '../api';
import { useLatest } from '../latest';
import { audience, canPost, computers, contact, draftFrom, messagesFor, mine, people, person, reactions, sessionOf, topicKey, topicLabel, workOf, type Discussion } from '../team';
import type { PostAction, SharedPage, SharedTurn, TeamMessage, TeamTopic } from '../types';
import { Face } from './ProjectTeam';
import type { Room } from './TeamRoom';
import { Button, CheckBox, cx, Icon, STATUS_WORD } from './primitives';

type Props = Room & { topic: TeamTopic; focus?: string; thread?: Discussion };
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

interface MessageDraft {
  body: string;
  action: PostAction;
  mention: string[];
  link: TeamTopic | null;
  choice: string;
  target: Target;
}

// Private drafts live only in this window. The room and thread are both part
// of the key. A send can finish after leaving and reopening a conversation.
export class TeamDrafts {
  private values = new Map<string, MessageDraft>();
  private listeners = new Set<() => void>();
  subscribe = (f: () => void) => {
    this.listeners.add(f);
    return () => { this.listeners.delete(f); };
  };
  forget(room: string) {
    for (const key of this.values.keys()) if (JSON.parse(key)[0] === room) this.put(key);
  }
  appendPrompt(room: string, topic: SessionTopic, text: string) {
    const key = JSON.stringify([room, topicKey(topic), null]);
    const old = this.get(key);
    this.put(key, {
      action: 'discuss', mention: [], link: null, choice: '', target: {}, ...old,
      body: old?.body ? old.body + '\n\n' + text : text,
    });
  }
  get(key: string) { return this.values.get(key); }
  put(key: string, value?: MessageDraft) {
    if (value) this.values.set(key, value);
    else this.values.delete(key);
    this.listeners.forEach((f) => f());
  }
}

function useMessageDraft({drafts, view: v, topic, thread}: Props) {
  const key = JSON.stringify([v.room, topicKey(topic), thread?.root.id]);
  const current = useSyncExternalStore(drafts.subscribe, () => drafts.get(key));
  // Default to an online computer on opening. Never redirect an unsent DM
  // just because the chosen computer went to sleep while we were away.
  const [empty, setEmpty] = useState<MessageDraft>(() => {
    const choices = topic.kind === 'direct' ? computers(v, topic.to) : [];
    const choice = choices.find((d) => v.active.some((a) => a.member === d.id))?.id ??
      (topic.kind === 'direct' ? topic.to : '');
    return {body: '', action: 'discuss', mention: [], link: null, choice, target: {}};
  });
  const update = (next: Partial<MessageDraft>) => drafts.put(key, {...drafts.get(key) ?? empty, ...next});
  const clear = () => {
    if (drafts.get(key) !== current) return;
    if (current) setEmpty({...empty, choice: current.choice});
    drafts.put(key);
  };
  return {value: current ?? empty, update, clear};
}

function Compose({view: v, topic, project, thread, busy, change, editor, onType, sent}: Props & {
  editor: ReturnType<typeof useMessageDraft>; sent: () => void;
}) {
  const {value: {body, action, mention, link, target, choice}, update} = editor;
  const box = useRef<HTMLTextAreaElement>(null);
  const mentions = useTeamMentions(v, body, (body) => update({body}), topic.kind === 'direct' ? topic.to : undefined);
  const {turn} = target;
  const reply = thread?.root ?? target.reply;
  const destinations = topic.kind === 'direct' ? computers(v, topic.to) : [];
  const recipient = reply ? contact(v, reply) : choice;
  const group = topic.kind === 'direct' && !reply ? audience(v, topic.to) : '';
  const together = !!group && group === recipient;
  const missing = topic.kind === 'direct' && !together && !destinations.some((d) => d.id === recipient);
  const review = topic.kind === 'session' || topic.kind === 'pull';
  const typing = new Set(v.active.filter((a) => !mine(v, a.member) && a.presence.typing &&
    a.presence.looking && topicKey(a.presence.looking) === topicKey(topic)).map((a) => person(v, a.member)));
  if (!canPost(v, topic)) return <p className="ca-team-callout">Read only. {review && 'Ask the host for comment access.'}</p>;
  return <form className="ca-team-compose" onSubmit={async (e) => {
    e.preventDefault();
    if (busy || missing || !body.trim()) return;
    box.current?.focus();
    const post = {topic, action, body: body.trim(), mention: [...new Set([...mention, ...mentions.ids])], link, reply: reply?.id ?? null, anchor: turn?.id ?? reply?.post.anchor ?? null};
    const result = topic.kind === 'direct'
      ? together ? await change({kind: 'directAll', person: topic.to, recipients: JSON.parse(group), post})
        : await change({kind: 'direct', person: topic.to, post: {...post, topic: {kind: 'direct', to: recipient ?? ''}}})
      : await change({kind: 'post', post});
    if (result !== false) {
      editor.clear(); sent();
    }
  }}>
    {typing.size > 0 && <span>{[...typing].join(', ')} typing…</span>}
    {((destinations.length > 1 && !thread) || missing) && <label>Send to
      <select aria-label="Recipient computer" disabled={!!reply} value={missing ? '' : recipient} onChange={(e) => update({choice: e.target.value})}>
        {missing && <option disabled value="">Choose a computer</option>}
        {group && <option value={group}>All {destinations.length} computers</option>}
        {destinations.map((m) => <option key={m.id} value={m.id}>
          {m.name} · {v.active.some((a) => a.member === m.id) ? 'Online' : 'Offline'}
        </option>)}
      </select>
    </label>}
    {!thread && (reply || turn) && <div className="ca-team-line"><span>{reply ? 'Reply to ' + person(v, reply.author) + ' · ' + reply.post.body : 'On turn · ' + turn?.text}</span>
      <Button size="sm" icon="x" aria-label="Cancel reply" onClick={() => update({target: {}})} /></div>}
    {mention.length > 0 && <div className="ca-team-line">{mention.map((id) => <Button size="sm" key={id}
      onClick={() => update({mention: mention.filter((m) => m !== id)})}>@{person(v, id)} ×</Button>)}</div>}
    {mentions.menu}
    <textarea onSelect={mentions.onSelect} onBlur={mentions.close} ref={box} aria-label="Message teammates" rows={2} readOnly={busy} value={body} onChange={(e) => { update({body: e.target.value}); onType(topic); }}
      onKeyDown={(e) => {
        if (mentions.onKeyDown(e)) return;
        if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
          e.preventDefault();
          e.currentTarget.form?.requestSubmit();
        }
      }}
      placeholder={thread ? 'Reply in thread' : review ? 'Add a comment' : 'Message ' + topicLabel(v, topic) + ' in ' + project} />
    <div className="ca-team-line">
      {review && <select aria-label="Message type" value={action} onChange={(e) => update({action: e.target.value as PostAction})}>
        <option value="discuss">Comment</option><option value="suggest">Suggestion</option><option value="handoff">Handoff</option>
        <option value="approve">Looks good</option><option value="changes">Request changes</option>
      </select>}
      {topic.kind !== 'direct' && <select aria-label="Mention" value="" onChange={(e) => update({mention: [...mention, e.target.value]})}>
        <option value="" disabled>@</option>
        {people(v).filter((m) => !mine(v, m.id) && !mention.includes(m.id)).map((m) => <option key={m.id} value={m.id}>{m.name}</option>)}
      </select>}
      <Links view={v} link={link} setLink={(link) => update({link})} />
      <select aria-label="Add emoji" value="" onChange={(e) => { update({body: body + e.target.value}); box.current?.focus(); }}>
        <option value="" disabled>☺</option>
        {reactions.map((r) => <option key={r}>{r}</option>)}
      </select>
      <Button size="sm" variant="primary" type="submit" icon="send" title="Send" aria-label="Send" disabled={busy || missing || !body.trim()} />
    </div>
  </form>;
}

function jump(id: string, side = false) {
  document.getElementById((side ? 'ca-team-reply-' : 'ca-team-msg-') + id)?.scrollIntoView({block: 'center'});
}

function Attachment({room, link}: {room: Props; link: TeamTopic}) {
  if (link.kind === 'direct') return null;
  const {view: v, open, detail} = room;
  const { trees, pulls } = workOf(v);
  const session = link.kind === 'session' ? sessionOf(v, link) : null;
  const pr = pulls.get(topicKey(link))?.pr;
  const tree = trees.find((w) => link.kind === 'session' ? w.owner === link.owner && w.tree.sessions.some((s) => s.id === link.id) :
    link.kind === 'pull' && w.tree.repo === link.repo && w.tree.pr?.number === link.number);
  const label = link.kind === 'session' ? 'Session' : link.kind === 'pull' ? 'Pull request' : 'Channel';
  const status = session ? STATUS_WORD[session.status] : pr ? pr.failed ? 'Checks failed' : pr.pending ? 'Checks pending' : pr.passed ? 'Checks passed' : pr.state : '';
  return <button className="ca-team-attachment" type="button" onClick={() =>
    link.kind === 'channel' || topicKey(room.place.to) === topicKey(link) ? open(link) : detail(link)}>
    <Icon name={session ? 'terminal' : pr ? 'pr' : 'link'} size={16} />
    <span><strong>{session?.title || topicLabel(v, link)}</strong><span>{label}{tree?.tree.branch && ' · ' + tree.tree.branch}</span></span>
    {status && <span>{status}</span>}<Icon name="chevron-right" size={14} />
  </button>;
}

function Message({room, m, picked, toggle}: {room: Props; m: TeamMessage; picked: boolean; toggle: () => void}) {
  const {view: v, topic, focus, thread, change, busy, reply, groups, saved, save} = room;
  const {post: p, id} = m;
  const group = groups.byId.get(id)!;
  const chips = group.reactions.get(id);
  const send = (body: string, action: PostAction = 'discuss') => {
    const post = {topic, body, action, reply: m.id, anchor: action === 'resolve' ? m.post.anchor : null, mention: [], link: null};
    if (topic.kind !== 'direct') return void change({kind: 'post', post});
    const to = contact(v, m);
    if (to) void change({kind: 'direct', person: topic.to, post: {...post, topic: {kind: 'direct', to}}});
  };
  const count = group.replies.length;
  const unread = group.replies.some((r) => v.unread.includes(r.id));
  const own = mine(v, m.author);
  const via = topic.kind === 'direct' && computers(v, topic.to).length > 1 && v.members.find((d) => d.id === contact(v, m));
  const enabled = canPost(v, topic) && p.action !== 'resolve';
  return <article className={cx('ca-team-post', (picked || focus === id && !thread) && 'is-selected')} id={(thread ? 'ca-team-reply-' : 'ca-team-msg-') + id}>
    <Face view={v} id={m.author} />
    <div className="ca-team-text">
      <div className="ca-team-by">
        <strong>{own ? 'You' : person(v, m.author)}</strong>
        {via && <span>{own ? 'To ' : 'From '}{via.name}</span>}
        <time title={new Date(m.at).toLocaleString()}>{v.queued.includes(id) ? 'Queued' : time(m)}</time>
        {saved.includes(id) && <Icon name="pin" size={13} />}
        {p.action !== 'discuss' && <strong>{ACTION[p.action]}</strong>}
        {group.resolved && !thread && 'Resolved'}
      </div>
      {p.anchor && <Button size="sm" variant="ghost" onClick={() => document.getElementById('ca-team-turn-' + p.anchor)?.scrollIntoView({block: 'center'})}>On a turn · {p.anchor.slice(0, 6)}</Button>}
      <p><MentionText view={v} post={p} /></p>
      {p.link && <Attachment room={room} link={p.link} />}
      {chips && <div className="ca-team-chips">{Array.from(chips, ([emoji, ids]) =>
        <Button key={emoji} size="sm" title={ids.map((x) => person(v, x)).join(', ')} aria-pressed={ids.some((x) => mine(v, x))}
          disabled={!enabled || busy || ids.some((x) => mine(v, x))} onClick={() => send(emoji)}>{emoji} {ids.length}</Button>)}</div>}
      {!thread && count > 0 && <button type="button" className="ca-team-replies" onClick={() => reply(m)}>
        {Array.from(new Set(group.replies.map((r) => r.author))).slice(0, 3).map((id) => <Face key={id} view={v} id={id} />)}
        <strong>{count} {count === 1 ? 'reply' : 'replies'}</strong> {unread ? <strong>Unread</strong> : 'Last reply ' + time(group.replies[count - 1])}
        <Icon name="chevron-right" size={12} />
      </button>}
    </div>
    <div className="ca-team-tools">
      {enabled && <>
        <select aria-label="React" value="" disabled={busy} onChange={(e) => send(e.target.value)}>
          <option value="" disabled>☺</option>
          {reactions.map((r) => <option key={r} disabled={chips?.get(r)?.some((x) => mine(v, x))}>{r}</option>)}
        </select>
        {!thread && <Button variant="ghost" size="sm" icon="message" title="Reply" aria-label="Reply" onClick={() => reply(m)} />}
        {!thread && !group.resolved && <Button variant="ghost" size="sm" icon="circle-check" title="Resolve" aria-label="Resolve" disabled={busy} onClick={() => send('Resolved', 'resolve')} />}
      </>}
      <Button variant="ghost" size="sm" icon="pin" title="Save in Inbox" aria-label="Save in Inbox" aria-pressed={saved.includes(id)} onClick={() => save(id)} />
      <Button variant="ghost" size="sm" icon="check" title="Select for draft" aria-label="Select for draft" aria-pressed={picked} onClick={toggle} />
    </div>
  </article>;
}

function time(m: TeamMessage) {
  return new Date(m.at).toLocaleTimeString([], {hour: 'numeric', minute: '2-digit'});
}

function day(m: TeamMessage) {
  const date = new Date(m.at);
  return date.toDateString() === new Date().toDateString() ? 'Today' : date.toLocaleDateString();
}

export function TeamThread(props: Props) {
  const { view: v, topic, project, thread, focus, groups, change, draft, botSessions } = props;
  const editor = useMessageDraft(props);
  const target = editor.value.target;
  const [picked, setPicked] = useState<string[]>([]);
  const all = messagesFor(v, topic);
  const messages = thread ? [thread.root, ...thread.replies] : all.filter((m) => groups.byId.get(m.id)?.root === m);
  const ids = new Set(v.unread);
  const unread = all.filter((m) => {
    if (!ids.has(m.id)) return false;
    const g = groups.byId.get(m.id)!;
    return thread ? g === thread : g.root === m || !g.replies.includes(m) && m.post.reply === g.root.id;
  }).map((m) => m.id);
  const unseen = useLatest(unread);
  const update = useLatest(change);
  const feed = useRef<HTMLDivElement>(null);
  const follow = useRef(!focus || !!thread);
  const [firstNew] = useState(unread[0]);
  const session = topic.kind === 'session' && sessionOf(v, topic);
  const localKey = topic.kind === 'session' && topic.owner === v.me ? v.localKeys[topic.id] : undefined;
  const root = thread?.root.id;
  useEffect(() => {
    if (focus && focus !== root) {
      follow.current = false;
      jump(focus, !!root);
    }
  }, [focus, root]);
  useEffect(() => {
    const el = feed.current;
    if (el && follow.current) el.scrollTop = el.scrollHeight;
  }, [messages.length]);
  useEffect(() => {
    if (props.covered || !unseen.current.length || !feed.current) return;
    // In compact windows the detail pane replaces the channel until it's closed.
    const mark = () => {
      if (!document.hidden && feed.current?.clientHeight && unseen.current.length) void update.current({kind: 'seen', ids: unseen.current});
    };
    const resize = new ResizeObserver(mark);
    resize.observe(feed.current);
    document.addEventListener('visibilitychange', mark);
    return () => { resize.disconnect(); document.removeEventListener('visibilitychange', mark); };
  }, [unread.length, unseen, update, props.covered]);

  const quote = () => draftFrom(v, messages.filter((m) => picked.includes(m.id)));
  return <section className="ca-team-thread">
    {!thread && topic.kind === 'session' && session && session.conversation &&
      <Conversation project={project} topic={topic} name={person(v, topic.owner)} comment={canPost(v, topic)}
        anchor={target.turn?.id} messages={messages} jump={jump} setAnchor={(turn) => editor.update({target: {turn}})}
        fork={(text) => draft(null, 'Selected turns from ' + topicLabel(v, topic) + '\n\n' + text)} />}
    {!thread && topic.kind === 'session' && (!session || !session.conversation) && <p>{session && v.cached?.some((a) => a.member === topic.owner)
      ? person(v, topic.owner) + ' shared this from a computer that is offline. Only saved activity and discussion are available.'
      : session ? 'Conversation text is private.' : 'Session offline or no longer shared.'}</p>}
    {!thread && topic.kind === 'pull' && <p>Feedback stays here. It does not submit a review on GitHub.</p>}
    <div className="ca-team-messages" ref={feed} onScroll={(e) => {
      const el = e.currentTarget;
      follow.current = el.scrollHeight - el.scrollTop - el.clientHeight < 32;
    }}>
      {!messages.length && <p>Start the discussion here.</p>}
      {messages.map((m, i) => <div key={m.id}>
        {thread && i === 1 && <div className="ca-team-divider">{thread.replies.length} {thread.replies.length === 1 ? 'reply' : 'replies'}</div>}
        {!thread && (!i || day(messages[i - 1]) !== day(m)) && <div className="ca-team-divider">{day(m)}</div>}
        {firstNew === m.id && <div className="ca-team-divider is-new">New</div>}
        <Message room={props} m={m} picked={picked.includes(m.id)} toggle={() => setPicked(picked.includes(m.id) ? picked.filter((x) => x !== m.id) : [...picked, m.id])} />
      </div>)}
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
    <Compose {...props} editor={editor} sent={() => {
      follow.current = true;
      if (feed.current) feed.current.scrollTop = feed.current.scrollHeight;
    }} />
  </section>;
}
