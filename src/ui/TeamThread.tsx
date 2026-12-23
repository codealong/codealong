// A channel's, a person's or a PR's discussion in Team. A session's is its comments, in the
// session's own conversation in Sessions (TeammateSession.tsx): Team opens it there. Its box is a
// reply box's (SessionReply.css): the text, and at its foot, quiet chips for what goes with it
// (`BoxMenu`) and the round Send.
import { useEffect, useRef, useState, useSyncExternalStore } from 'react';
import { MentionText, useTeamMentions } from './TeamMentions';
import { botAnswer, sharedBots, teamBots, withoutCopy, type MentionBot } from '../teamMentions';
import { answeredBy, learnedIn, useTeamBots } from '../teamBots';
import { openBotDialog, openTeamBot } from '../botDialog';
import { useLatest } from '../latest';
import { agoPhrase } from '../format';
import { audience, canPost, checksSaid, computers, contact, dayLabel, draftFrom, messagesFor, mine, person, personId, reactions, sessionOf, topicKey, topicLabel, workOf, type Discussion } from '../team';
import type { BotItem, PostAction, TeamBot, TeamMemory, TeamMessage, TeamTopic, TeamView } from '../types';
import { BotMark, Face } from './ProjectTeam';
import type { Room } from './TeamRoom';
import { BoxMenu } from './ModelMenu';
import type { PickerSection } from './Picker';
import { BoxText, Button, cx, Icon, PR_ICON, PR_WORD, Select, StatusGlyph } from './primitives';
import { useDismiss } from './useDismiss';

type Props = Room & { topic: TeamTopic; focus?: string; thread?: Discussion };
const ACTION = { discuss: 'Message', resolve: 'Resolved', suggest: 'Suggestion', handoff: 'Handoff', approve: 'Looks good', changes: 'Changes requested' };
/** What a message on a PR can be, as its box's chip offers them. */
const KINDS: { id: PostAction; label: string }[] = [
  { id: 'discuss', label: 'Comment' }, { id: 'suggest', label: 'Suggestion' }, { id: 'handoff', label: 'Handoff' },
  { id: 'approve', label: 'Looks good' }, { id: 'changes', label: 'Request changes' },
];
/** The most lines the box grows to, as a reply box does. */
const LINES = 8;

const checked = (on: boolean) => <span className="ca-picker-check">{on ? <Icon name="check" size={14} /> : null}</span>;

/** The shared work a message can link to, as the link chip's menu lists it. */
function linkable(v: TeamView): { topic: TeamTopic; section: string }[] {
  const { trees, pulls } = workOf(v);
  const all = [
    ...trees.flatMap(({ owner, tree }) => tree.sessions.map((s) => ({ topic: { kind: 'session', owner, id: s.id } as TeamTopic, section: 'Sessions' }))),
    ...Array.from(pulls.values(), ({ repo, pr }) => ({ topic: { kind: 'pull', repo, number: pr.number } as TeamTopic, section: 'PRs' })),
    ...v.channels.map((name) => ({ topic: { kind: 'channel', name } as TeamTopic, section: 'Channels' })),
  ];
  return Array.from(new Map(all.map((t) => [topicKey(t.topic), t])).values());
}

/** The link chip: the work a message links to, picked from the team's shared work. */
function LinkMenu({ view: v, link, setLink, done }: { view: TeamView; link: TeamTopic | null; setLink: (t: TeamTopic | null) => void; done: () => void }) {
  const items = linkable(v);
  const value = link ? topicKey(link) : null;
  const sections: PickerSection[] = ['Sessions', 'PRs', 'Channels'].map((head) => ({
    key: head, head, options: items.filter((i) => i.section === head).map(({ topic }) => {
      const label = topicLabel(v, topic);
      return { id: topicKey(topic), text: label, label, lead: checked(topicKey(topic) === value) };
    }),
  }));
  if (link) sections.unshift({ key: 'none', options: [{ id: '', text: 'No link', label: 'No link', lead: checked(false) }] });
  return <BoxMenu kind="place" icon="link" iconSize={11} label={link ? topicLabel(v, link) : 'Link work'} title="Link shared work: a session, a PR or a channel"
    sections={sections} value={value} placeholder="Find shared work" onDone={done}
    onPick={(id) => setLink(items.find((i) => topicKey(i.topic) === id)?.topic ?? null)} />;
}

interface MessageDraft {
  body: string;
  action: PostAction;
  link: TeamTopic | null;
  choice: string;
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
  get(key: string) { return this.values.get(key); }
  /** Starts a message with these words, under what's written there already. */
  start(v: TeamView, topic: TeamTopic, text: string, link: TeamTopic) {
    const key = draftKey(v, topic);
    const was = this.get(key) ?? emptyDraft(v, topic);
    if (was.body.includes(text)) return;
    this.put(key, { ...was, body: was.body.trim() ? `${was.body.trimEnd()}\n\n${text}` : text, link: was.link ?? link });
  }
  put(key: string, value?: MessageDraft) {
    if (value) this.values.set(key, value);
    else this.values.delete(key);
    this.listeners.forEach((f) => f());
  }
}

const draftKey = (v: TeamView, topic: TeamTopic, thread?: string) => JSON.stringify([v.room, topicKey(topic), thread]);

// Default to an online computer on opening. Never redirect an unsent DM
// just because the chosen computer went to sleep while we were away.
function emptyDraft(v: TeamView, topic: TeamTopic): MessageDraft {
  const choices = topic.kind === 'direct' ? computers(v, topic.to) : [];
  const choice = choices.find((d) => v.active.some((a) => a.member === d.id))?.id ??
    (topic.kind === 'direct' ? topic.to : '');
  return {body: '', action: 'discuss', link: null, choice};
}

function useMessageDraft({drafts, view: v, topic, thread}: Props) {
  const key = draftKey(v, topic, thread?.root.id);
  const current = useSyncExternalStore(drafts.subscribe, () => drafts.get(key));
  const [empty, setEmpty] = useState(() => emptyDraft(v, topic));
  const update = (next: Partial<MessageDraft>) => drafts.put(key, {...drafts.get(key) ?? empty, ...next});
  const clear = () => {
    if (drafts.get(key) !== current) return;
    if (current) setEmpty({...empty, choice: current.choice});
    drafts.put(key);
  };
  return {value: current ?? empty, update, clear};
}

/** Which of a person's computers a direct message goes to, where they have more than one: a chip
 *  at the box's foot, as a session's box says where it runs. A reply goes where the message it
 *  answers came from, so it only says that. */
function Recipient({ view: v, to, value, group, missing, fixed, pick, done }: {
  view: TeamView; to: string; value: string; group: string; missing: boolean; fixed: boolean; pick: (id: string) => void; done: () => void;
}) {
  const destinations = computers(v, to);
  const online = (id: string) => v.active.some((a) => a.member === id);
  const options = [
    ...group ? [{ id: group, text: `All ${destinations.length} computers`, label: `All ${destinations.length} computers`, lead: checked(value === group) }] : [],
    ...destinations.map((m) => ({ id: m.id, text: m.name, label: m.name, detail: online(m.id) ? 'Online' : 'Offline', lead: checked(value === m.id) })),
  ];
  const name = value === group ? `all ${destinations.length} computers` : destinations.find((d) => d.id === value)?.name;
  return <BoxMenu kind="place" icon="device-desktop" iconSize={11} label={missing ? 'Choose a computer' : `To ${name ?? person(v, to)}`}
    title={fixed ? 'A reply goes to the computer the message came from' : `Which of ${person(v, to)}’s computers it goes to`}
    disabled={fixed} sections={[{ key: 'computers', options }]} value={missing ? null : value} placeholder="Find a computer" onPick={pick} onDone={done} />;
}

function Compose({view: v, topic, project, thread, busy, change, editor, onType, sent}: Props & {
  editor: ReturnType<typeof useMessageDraft>; sent: () => void;
}) {
  const {value: {body, action, link, choice}, update} = editor;
  const box = useRef<HTMLTextAreaElement>(null);
  const reply = thread?.root;
  const destinations = topic.kind === 'direct' ? computers(v, topic.to) : [];
  const recipient = reply ? contact(v, reply) : choice;
  const group = topic.kind === 'direct' && !reply ? audience(v, topic.to) : '';
  const together = !!group && group === recipient;
  const shared = useTeamBots();
  const mentions = useTeamMentions(v, body, (body) => update({body}), topic.kind === 'direct' ? topic.to : undefined,
    askable(v, topic, together ? destinations.map((d) => d.id) : [recipient ?? ''], shared));
  // A shared bot answers you by your own copy: with none, there's nobody to send it to.
  const missingCopy = withoutCopy(mentions.asked);
  const missing = topic.kind === 'direct' && !together && !destinations.some((d) => d.id === recipient);
  const review = topic.kind === 'session' || topic.kind === 'pull';
  const typing = new Set(v.active.filter((a) => !mine(v, a.member) && a.presence.typing &&
    a.presence.looking && topicKey(a.presence.looking) === topicKey(topic)).map((a) => person(v, a.member)));
  if (!canPost(v, topic)) return <p className="ca-team-callout">Read only. {review && 'Ask the host for comment access.'}</p>;
  const focus = () => box.current?.focus();
  const empty = !body.trim();
  const submit = async () => {
    if (busy || missing || empty || missingCopy.length) return;
    focus();
    const post = {topic, action, body: body.trim(), mention: mentions.ids, link, reply: reply?.id ?? null, anchor: reply?.post.anchor ?? null};
    const result = topic.kind === 'direct'
      ? together ? await change({kind: 'directAll', person: topic.to, recipients: JSON.parse(group), post})
        : await change({kind: 'direct', person: topic.to, post: {...post, topic: {kind: 'direct', to: recipient ?? ''}}})
      : await change({kind: 'post', post});
    if (result !== false) {
      editor.clear(); sent();
    }
  };
  return <div className="ca-composer ca-team-box">
    {mentions.menu}
    <div className="ca-composer-field" onMouseDown={(e) => {
      if ((e.target as Element).closest('button, textarea, .ca-picker')) return;
      e.preventDefault();
      focus();
    }}>
      <BoxText ref={box} value={body} lines={LINES} aria-label="Message teammates" readOnly={busy}
        hint={thread ? 'Reply in thread' : review ? 'Add a comment' : 'Message ' + topicLabel(v, topic) + ' in ' + project}
        onSelect={mentions.onSelect} onBlur={mentions.close}
        onChange={(e) => { update({body: e.target.value}); onType(topic); }}
        onKeyDown={(e) => {
          if (mentions.onKeyDown(e)) return;
          if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
            e.preventDefault();
            void submit();
          }
        }} />
      <div className="ca-composer-footrow">
        <div className="ca-composer-tools ca-composer-who">
          {topic.kind === 'direct' && ((destinations.length > 1 && !thread) || missing) &&
            <Recipient view={v} to={topic.to} value={recipient ?? ''} group={group} missing={missing} fixed={!!reply} pick={(choice) => update({choice})} done={focus} />}
          {review && <BoxMenu kind="mode" icon="message" iconSize={11} label={KINDS.find((k) => k.id === action)?.label ?? 'Comment'}
            title="What it is: a comment, a suggestion, a handoff, or what you make of the change" placeholder="Kind" value={action} onDone={focus}
            sections={[{key: 'kinds', options: KINDS.map((k) => ({id: k.id, text: k.label, label: k.label, lead: checked(k.id === action)}))}]}
            onPick={(id) => update({action: id as PostAction})} />}
          <LinkMenu view={v} link={link} setLink={(link) => update({link})} done={focus} />
          {missingCopy.length > 0 ? <span className="ca-team-addcopy" role="status"><Icon name="robot" size={11} />
            You have no copy of {missingCopy[0].name} yet, so nothing is sent. <button type="button" className="ca-linkbtn" onClick={() => openTeamBot(missingCopy[0])}>Add</button></span>
          : mentions.asked.length > 0 && <span className="ca-team-typing" role="status"><Icon name="robot" size={11} />
            {mentions.asked.map((b) => b.name).join(', ')} {mentions.asked.length === 1 ? 'answers' : 'answer'} {thread || reply ? 'in this thread' : 'in its thread'}</span>}
          {typing.size > 0 && <span className="ca-team-typing" role="status">{[...typing].join(', ')} typing…</span>}
        </div>
        <div className="ca-composer-buttons">
          <button type="button" className="ca-composer-send" aria-label="Send" title="Send (⏎)" disabled={busy || missing || empty || missingCopy.length > 0} onClick={() => void submit()}>
            <Icon name="arrow-up" size={16} stroke={2} />
          </button>
        </div>
      </div>
    </div>
  </div>;
}

/** The bots a message in `topic` can ask (engine sharing/network/botasks.rs): in a channel, any the
 *  team's online computers offer; in a direct message, only those of this computer and of the one
 *  it goes to (`to`), which are the two that have it; and in either, those the team shares, which
 *  your own copy answers. None in a PR's discussion. */
function askable(v: TeamView, topic: TeamTopic, to: string[], shared: readonly TeamBot[]): MentionBot[] {
  if (topic.kind === 'channel') return [...sharedBots(v, shared), ...teamBots(v)];
  return topic.kind === 'direct' ? [...sharedBots(v, shared), ...teamBots(v, (c) => c === v.me || to.includes(c))] : [];
}

/** The reactions a message can be given, from its hover tools: a small menu of them. */
function ReactMenu({ taken, disabled, react }: { taken: (emoji: string) => boolean; disabled: boolean; react: (emoji: string) => void }) {
  const [open, setOpen] = useState(false);
  const menu = useRef<HTMLDivElement>(null);
  useDismiss(menu, () => setOpen(false), { when: open });
  return <div className="ca-team-react" ref={menu}>
    <Button variant="ghost" size="sm" icon="mood-smile" title="React" aria-label="React" aria-expanded={open} disabled={disabled} onClick={() => setOpen(!open)} />
    {open && <div className="ca-menu ca-team-reactions" role="menu" aria-label="Reactions">
      {reactions.map((r) => <button key={r} type="button" role="menuitem" disabled={taken(r)} onClick={() => { setOpen(false); react(r); }}>{r}</button>)}
    </div>}
  </div>;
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
  const branch = tree?.tree.branch;
  const more = link.kind === 'session' ? [person(v, link.owner), branch] : link.kind === 'pull' ? [link.repo, pr && (checksSaid(pr) ?? PR_WORD[pr.state])] : [];
  return <button className="ca-team-attachment" type="button" onClick={() =>
    link.kind !== 'pull' || topicKey(room.place.to) === topicKey(link) ? open(link) : detail(link)}>
    {session ? <StatusGlyph status={session.status} /> : <Icon name={pr ? pr.failed ? 'pr-failing' : PR_ICON[pr.state] : 'link'} size={14} />}
    <strong>{session?.title || (link.kind === 'pull' ? `#${link.number}` : topicLabel(v, link))}</strong>
    {more.some(Boolean) && <span>{more.filter(Boolean).join(' · ')}</span>}
  </button>;
}

/** What a copy added to team memory as it answered, under its answer: a click shows it all. */
function Learned({entries, bot, bots}: {entries: TeamMemory[]; bot: TeamBot; bots: readonly BotItem[]}) {
  const show = () => {
    const own = bots.find((b) => b.id === bot.copy);
    if (own) openBotDialog(own, 'memory');
    else openTeamBot(bot);
  };
  return <>{entries.map((k) => <button key={k.id} type="button" className="ca-teambot-learned" title={k.text} onClick={show}>
    <Icon name="notes" size={12} /><strong>Added to team memory</strong><span>{k.text}</span></button>)}</>;
}

/** One message: a teammate's under their name, yours at the right as in a session's conversation,
 *  with when you sent it under it. */
function Message({room, m, now, learned, picked, toggle}: {room: Props; m: TeamMessage; now: number; learned?: TeamMemory[]; picked: boolean; toggle: () => void}) {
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
  const fresh = group.replies.filter((r) => v.unread.includes(r.id)).length;
  const own = mine(v, m.author);
  // Which of their computers, where they have more than one, unless it's named as they are.
  const via = topic.kind === 'direct' && computers(v, topic.to).length > 1 && v.members.find((d) => d.id === contact(v, m));
  const enabled = canPost(v, topic) && p.action !== 'resolve';
  // A bot's answer is the bot's, on the computer of the person whose bot it is.
  const bot = botAnswer(m);
  const shared = answeredBy(useTeamBots(), bot?.id ?? '-');
  const yours = own && !bot;
  const by = <div className="ca-team-by">
    {!yours && <>{bot ? <BotMark view={v} id={bot.id} emoji={shared?.emoji} /> : <Face view={v} id={m.author} />}
      <strong>{bot ? bot.name : person(v, m.author)}</strong></>}
    {bot && <span>{(own ? 'Your ' : person(v, m.author) + '’s ') + (shared ? 'copy' : 'bot')}</span>}
    {via && via.name !== person(v, topic.to) && <span>{own ? 'To ' : 'From '}{via.name}</span>}
    {p.action !== 'discuss' && <strong>{ACTION[p.action]}</strong>}
    {group.resolved && !thread && <span>Resolved</span>}
    {saved.includes(id) && <Icon name="pin" size={13} title="Saved" />}
    <time title={new Date(m.at).toLocaleString()}>{v.queued.includes(id) ? 'Queued' : agoPhrase(m.at, now)}</time>
  </div>;
  return <article className={cx('ca-team-post', yours && 'is-yours', (picked || focus === id && !thread) && 'is-selected')} aria-label={yours ? 'You' : bot?.name ?? person(v, m.author)} id={(thread ? 'ca-team-reply-' : 'ca-team-msg-') + id}>
    {!yours && by}
    <p><MentionText view={v} post={p} /></p>
    {p.link && <Attachment room={room} link={p.link} />}
    {shared && learned && <Learned entries={learned} bot={shared} bots={room.bots} />}
    {chips && <div className="ca-team-chips">{Array.from(chips, ([emoji, ids]) =>
      <Button key={emoji} size="sm" title={ids.map((x) => person(v, x)).join(', ')} aria-pressed={ids.some((x) => mine(v, x))}
        disabled={!enabled || busy || ids.some((x) => mine(v, x))} onClick={() => send(emoji)}>{emoji} {ids.length}</Button>)}</div>}
    {!thread && count > 0 && <button type="button" className="ca-team-replies" onClick={() => reply(m)}>
      {Array.from(new Set(group.replies.map((r) => r.author))).slice(0, 3).map((id) => <Face key={id} view={v} id={id} />)}
      <strong>{count} {count === 1 ? 'reply' : 'replies'}</strong>
      {fresh > 0 && <span className="ca-team-fresh">{fresh} new</span>}
      <span>{agoPhrase(group.replies[count - 1].at, now)}</span>
    </button>}
    {yours && by}
    <div className="ca-team-tools">
      {enabled && <>
        <ReactMenu disabled={busy} taken={(r) => !!chips?.get(r)?.some((x) => mine(v, x))} react={(r) => send(r)} />
        {!thread && <Button variant="ghost" size="sm" icon="message" title="Reply" aria-label="Reply" onClick={() => reply(m)} />}
        {!thread && !group.resolved && <Button variant="ghost" size="sm" icon="circle-check" title="Resolve" aria-label="Resolve" disabled={busy} onClick={() => send('Resolved', 'resolve')} />}
      </>}
      <Button variant="ghost" size="sm" icon="pin" title="Save in Inbox" aria-label="Save in Inbox" aria-pressed={saved.includes(id)} onClick={() => save(id)} />
      <Button variant="ghost" size="sm" icon="check" title="Select for draft" aria-label="Select for draft" aria-pressed={picked} onClick={toggle} />
    </div>
  </article>;
}

export function TeamThread(props: Props) {
  const { view: v, topic, thread, focus, groups, change, draft, botSessions } = props;
  const editor = useMessageDraft(props);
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

  const shared = useTeamBots();
  const learned = thread ? learnedIn(shared, thread.root.id, messages, (m) => botAnswer(m)?.id ?? null, (computer, who) => personId(v, computer) === who) : undefined;
  const now = Date.now();
  const day = (m: TeamMessage) => dayLabel(m.at, now);
  const quote = () => draftFrom(v, messages.filter((m) => picked.includes(m.id)));
  return <section className="ca-team-thread">
    {!thread && topic.kind === 'pull' && <p>Feedback stays here. It does not submit a review on GitHub.</p>}
    <div className="ca-team-messages" ref={feed} onScroll={(e) => {
      const el = e.currentTarget;
      follow.current = el.scrollHeight - el.scrollTop - el.clientHeight < 32;
    }}>
      {!messages.length && <p>Start the discussion here.</p>}
      {messages.map((m, i) => <div key={m.id}>
        {!thread && (!i || day(messages[i - 1]) !== day(m)) && <div className="ca-team-divider">{day(m)}</div>}
        {firstNew === m.id && <div className="ca-team-divider is-new">New</div>}
        <Message room={props} m={m} now={now} learned={learned?.get(m.id)} picked={picked.includes(m.id)} toggle={() => setPicked(picked.includes(m.id) ? picked.filter((x) => x !== m.id) : [...picked, m.id])} />
      </div>)}
    </div>
    {picked.length > 0 && <div className="ca-team-line">{picked.length} selected
      <Button size="sm" onClick={() => draft(null, quote())}>Draft new session</Button>
      {botSessions.length > 0 && <Select className="ca-team-filter" label="Draft for a local bot" value="" onPick={(key) => draft(key, quote())} options={[
        {id: '', label: 'Draft for bot', disabled: true}, ...botSessions.map((b) => ({id: b.key, label: b.name})),
      ]} />}
      <Button size="sm" variant="ghost" onClick={() => setPicked([])}>Clear</Button>
    </div>}
    <Compose {...props} editor={editor} sent={() => {
      follow.current = true;
      if (feed.current) feed.current.scrollTop = feed.current.scrollHeight;
    }} />
  </section>;
}
