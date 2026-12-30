// Starting or joining a project's team, and Team settings: who's in it and what each shares, and
// your own computers. Setup offers this computer’s current repositories when a person starts or
// joins; what's shared later is TeamSharing.tsx's.
import { useState } from 'react';
import { copyText } from '../clipboard';
import { count } from '../format';
import { computers, mine, online, people, person, sharing } from '../team';
import { SEES } from '../teamSharing';
import type { ProjectMember, TeamView } from '../types';
import { Button, CheckBox, Icon, Row, Seg, Select, Tabs } from './primitives';
import { Face, type RoomProps } from './ProjectTeam';
import { ShareOption, TeamSharing } from './TeamSharing';

type Props = Pick<RoomProps, 'project' | 'view' | 'change' | 'busy'>;

function IncludeComputers({checked, disabled, more, onChange}: {checked: boolean; disabled: boolean; more?: string | false; onChange: (enabled: boolean) => void}) {
  return <ShareOption label="Include my linked computers" says={['Computers linked in Devices join under your name if they have a project with the same name. Each chooses what to share.', more].filter(Boolean).join(' ')}
    on={checked} disabled={disabled} onChange={onChange} />;
}

const KEPT = 'Members keep copies of shared activity and discussions. Access changes take effect as computers reconnect. Conversations still open directly from their owner.';

export function JoinTeam({ project, change, busy }: Pick<Props, 'project' | 'change' | 'busy'>) {
  const [mode, setMode] = useState<'create' | 'join'>('create');
  const [include, setInclude] = useState(true);
  const [sessions, setSessions] = useState(true);
  const [replicate, setReplicate] = useState(true);
  const [name, setName] = useState('');
  const [code, setCode] = useState('');
  return <form className="ca-team-page ca-team-start" onSubmit={(e) => {
    e.preventDefault();
    void change(mode === 'join' ? { kind: 'join', name, code, sessions, computers: include } : { kind: replicate ? 'createReplicated' : 'create', name, sessions, computers: include });
  }}>
    <h3>{project}</h3><h2>{mode === 'join' ? 'Join a project team' : 'Start a project team'}</h2>
    <p>Bring channels, private messages and shared sessions together in {project}.</p>
    <Seg label="Set up a team" options={[{ id: 'create', label: 'Start a team' }, { id: 'join', label: 'Join with a code' }]} value={mode} onPick={setMode} />
    <p>Replacing a computer? Restore your identity in Settings › Devices before joining.</p>
    <label>Your name<input autoComplete="off" required value={name} onChange={(e) => setName(e.target.value)} /></label>
    <ShareOption label="Share project sessions from this computer" on={sessions} disabled={busy} onChange={setSessions}
      says="Teammates and their agents can see activity, session titles and emblems in the current repositories. While you’re online, teammates can also open earlier and future prompts and replies, including helpers of shared sessions. Text may contain secrets. Members can keep copies. Tool output, files and personal todos stay private." />
    <IncludeComputers checked={include} disabled={busy} onChange={setInclude} />
    {mode === 'join' ? <>
      <label>Invitation code<input autoComplete="off" spellCheck={false} required value={code} onChange={(e) => setCode(e.target.value)} /></label>
      <p>Ask the host to approve your request, including access for your linked computers if selected.</p>
      {code.trim().startsWith('cap2.') && <p>{KEPT}</p>}
    </> : <ShareOption label="Keep shared work available offline" on={replicate} disabled={busy} onChange={setReplicate}
      says={replicate ? KEPT : 'This computer hosts the team. Keep it online for live updates and channel delivery.'} />}
    <Button type="submit" variant="primary" disabled={busy || !name.trim() || (mode === 'join' && !code.trim())}>
      {mode === 'create' ? 'Start team' : 'Request access'}
    </Button>
  </form>;
}

function Invitations({ view: v, change, busy }: Props) {
  const [comment, setComment] = useState(false);
  const [contact, setContact] = useState('');
  const contacts = v.contacts ?? [];
  const selected = contacts.find((c) => c.alias === contact);
  const [single, setSingle] = useState<string[]>([]);
  const [code, setCode] = useState('');
  const [copied, setCopied] = useState(false);
  return <div className="ca-team-group ca-team-invite">
    <h2>Invite a teammate</h2>
    <p>Viewers can read shared work, edit team todos, chat in channels and send private messages. New members can read earlier discussions and team todos.</p>
    {(contacts.length > 0 || contact) && <label>Invite
      <Select label="Invite a known teammate" disabled={busy} value={contact} onPick={(c) => {setContact(c); setCode('');}} options={[
        {id: '', label: 'Anyone with the code'}, ...contact && !selected ? [{id: contact, label: 'Unavailable', disabled: true}] : [],
        ...contacts.map((c) => ({id: c.alias, label: c.name + ' · ' + c.project})),
      ]} />
    </label>}
    {selected && <p>Only {selected.name} can redeem this code from {selected.project}. You’ll still approve the request here.</p>}
    <label><CheckBox checked={comment} onChange={(on) => { setComment(on); setCode(''); }} />Also allow session comments</label>
    <div className="ca-team-line">
      <Button variant="primary" size="sm" disabled={busy || !!contact && !selected} onClick={async () => {
        const data = await change(selected ? {kind: 'invitePerson', comment, source: selected.source, alias: selected.alias} : {kind: 'invite', comment});
        if (data) { setCode(data); setCopied(false); }
      }}>{code ? 'Replace code' : 'Create invitation'}</Button>
      {code && <><input readOnly aria-label="Invitation code" value={code} onFocus={(e) => e.target.select()} />
        <Button size="sm" onClick={async () => setCopied(await copyText(code))}>{copied ? 'Copied' : 'Copy code'}</Button></>}
    </div>
    {code && <p>Send privately. One use, valid for 10 minutes. After they request access, you have 30 minutes to check their identity and approve.</p>}
    {v.pending.map((m) => <Row key={m.id} className="ca-team-row">
      <strong>{m.name} · {m.comment ? 'Can comment' : 'Viewer'}</strong>
      <span title={m.id}>{m.id.slice(0, 12)}</span>
      <label><CheckBox checked={!single.includes(m.id)} onChange={(on) => setSingle(on ? single.filter((id) => id !== m.id) : [...single, m.id])} />Allow their linked computers</label>
      <Button size="sm" disabled={busy} onClick={() => void change({kind: 'admit', id: m.id, allow: false})}>Decline</Button>
      <Button size="sm" variant="primary" disabled={busy} onClick={() => void change({kind: 'admit', id: m.id, allow: true, computers: !single.includes(m.id)})}>Approve</Button>
    </Row>)}
  </div>;
}

function ConfirmLink({view: v, device, busy, change}: Props & {device: string}) {
  const [code, setCode] = useState('');
  const name = v.members.find((m) => m.id === device)?.name;
  return <form className="ca-team-line" onSubmit={(e) => {
    e.preventDefault();
    if (!busy && code.trim()) void change({kind: 'confirmIdentity', device, code});
  }}>
    <strong title={device}>{name} · {device.slice(0, 8)}</strong>
    <input aria-label={'Code from ' + name} size={23} placeholder="Link code" autoComplete="off" spellCheck={false}
      value={code} onChange={(e) => setCode(e.target.value)} />
    <Button size="sm" disabled={busy} onClick={() => void change({kind: 'unlinkIdentity', device})}>Decline</Button>
    <Button size="sm" variant="primary" type="submit" disabled={busy || !code.trim()}>Confirm link</Button>
  </form>;
}

function MyDesktops({view: v}: Pick<Props, 'view'>) {
  const devices = v.members.filter((m) => mine(v, m.id) || v.automatic?.[m.id] === v.me);
  if (devices.length < 2) return null;
  return <div className="ca-team-people">
    {devices.map((d) => {
      const active = v.active.find((a) => a.member === d.id);
      const visible = !!active && (active.feed.worktrees.length || active.feed.todos.length);
      return <Row key={d.id} className="ca-team-row">
        <Icon name="device-desktop" size={14} />
        <strong>{d.id === v.me ? 'This computer' : d.name}</strong>
        {d.id === v.me ? v.options.activity ? 'Shares its work' : 'Shares nothing' :
          !active ? 'Offline' : visible ? 'Online · Shares its work' : 'Online · Shares nothing'}
      </Row>;
    })}
  </div>;
}

function MyComputers(props: Props) {
  const {view: v, change, busy} = props;
  const [owner, setOwner] = useState('');
  const [code, setCode] = useState('');
  const [copied, setCopied] = useState(false);
  const identity = v.identity ?? (v.me === v.host ? {owners: {} as Record<string, string>, requests: [], requesting: null} : null);
  if (!identity) return <p>Update the host’s Codealong app to link computers.</p>;
  if (v.joinedFrom) return <div className="ca-team-group"><h2>My computers</h2>
    <MyDesktops view={v} />
    <p>Joined through {person(v, v.joinedFrom)}. Manage linked computers on your original computer. Only work you approve here is shared.</p>
  </div>;
  const requests = identity.requests.filter((id) => !v.automatic?.[id]);
  const pending = identity.requesting;
  const linked = identity.owners[v.me] || computers(v, v.me).length > 1;
  const canRequest = !linked && v.me !== v.host;
  async function request(id: string) {
    const data = await change({kind: 'requestIdentity', owner: id});
    if (data) { setOwner(id); setCode(data); setCopied(false); }
  }
  return <div className="ca-team-group">
    <h2>My computers</h2>
    {!identity.owners[v.me] && !pending && <>
      <IncludeComputers checked={!!v.includeComputers} disabled={busy} onChange={(enabled) => void change({kind: 'includeComputers', enabled})}
        more={v.includeComputers && 'Turning this off removes the ones it added when the host reconnects. Private messages stay on the computers that exchanged them.'} />
      <MyDesktops view={v} />
    </>}
    {requests.length > 0 && <p>Only enter a code you generated on your own computer.</p>}
    {requests.map((device) => <ConfirmLink key={device} device={device} {...props} />)}
    {pending ? <>
      <p>On {person(v, pending)}, open Team settings › Computers and enter the code to link this computer.</p>
      <div className="ca-team-line">
        {code && owner === pending && <>
          <input readOnly size={23} aria-label="Link code" value={code} onFocus={(e) => e.target.select()} />
          <Button size="sm" onClick={async () => setCopied(await copyText(code))}>{copied ? 'Copied' : 'Copy code'}</Button>
        </>}
        <Button size="sm" disabled={busy} onClick={() => void request(pending)}>Replace code</Button>
        <Button size="sm" disabled={busy} onClick={() => void change({kind: 'unlinkIdentity', device: v.me})}>Cancel request</Button>
      </div>
    </> : <>
      {!identity.owners[v.me] && !v.includeComputers && !requests.length && <p>For manual linking, join on another computer with a separate invitation and a distinct name.</p>}
      {canRequest && <div className="ca-team-line">
        <label>Already a member?
          <Select label="Your name on the other computer" value={owner} onPick={setOwner} options={[
            {id: '', label: 'Choose your name'}, ...people(v).filter((m) => m.id !== v.me).map((m) => ({id: m.id, label: m.name})),
          ]} />
        </label>
        <Button size="sm" disabled={busy || !owner} onClick={() => void request(owner)}>Get link code</Button>
      </div>}
    </>}
  </div>;
}

/** What one computer shares with the team, under its row: how much there is, and which of Sharing's
 *  choices are on. Only its own person changes them. */
function Shares({ view: v, device }: { view: TeamView; device: string }) {
  const s = sharing(v, device);
  const has = [s.sessions > 0 && count(s.sessions, 'session'), s.dashboards > 0 && count(s.dashboards, 'dashboard')].filter(Boolean).join(' and ');
  const when = s.online ? '' : ' when last online';
  if (!s.choices) {
    const says = has ? `Shares ${has}${when}.${s.online ? ' Their Codealong needs an update to say what else.' : ''}` : s.online ? 'Shares no sessions now. Their Codealong needs an update to say more.' : 'What they share shows once they’re back.';
    return <p className="ca-team-shares">{says}</p>;
  }
  const { choices } = s;
  if (!choices.activity) return <p className="ca-team-shares">{has ? `Shares ${has}${when}, and no sessions.` : `Shares nothing${when}.`}</p>;
  return <div className="ca-team-shares">
    <span>Shares {has || (s.online ? 'sessions, none now' : 'sessions, none')}{when}</span>
    <ul aria-label="What they share">
      {SEES.map(({ of, word, label }) => <li key={of} className={choices[of] ? 'is-on' : undefined} title={`${label}: ${choices[of] ? 'shared' : 'not shared'}`} aria-label={`${word}: ${choices[of] ? 'shared' : 'not shared'}`}>
        <Icon name={choices[of] ? 'check' : 'x'} size={11} stroke={2} />{word}
      </li>)}
    </ul>
  </div>;
}

function MemberList({view: v, change, busy}: Props) {
  const [confirm, setConfirm] = useState('');
  const host = v.me === v.host;
  function computer(m: ProjectMember, grouped: boolean) {
    const automatic = v.automatic?.[m.id];
    const verified = v.identity?.verified?.[m.id];
    const sameKey = verified && verified === v.identity?.verified?.[v.identity.owners[m.id]];
    const unlink = !sameKey && !automatic && v.identity?.owners[m.id] && (v.me === m.id || v.me === v.identity.owners[m.id]);
    return <Row className="ca-team-row" key={m.id}>
      {grouped ? <Icon name="device-desktop" size={14} /> : <Face view={v} id={m.id} presence />}
      <div className="ca-team-who">
        <strong title={m.id}>{m.name}{m.id === v.me && (grouped ? ' (this computer)' : ' (you)')}</strong>
        <span>{v.active.some((a) => a.member === m.id) ? 'Online' : 'Offline'}
          {verified && !grouped && <span title={'Project identity · ' + verified}> · Verified {verified.slice(0, 8)}</span>}</span>
        <Shares view={v} device={m.id} />
      </div>
      {unlink && <Button size="sm" variant="ghost" disabled={busy} onClick={() => {
        if (confirm === 'unlink' + m.id) { setConfirm(''); void change({kind: 'unlinkIdentity', device: m.id}); }
        else setConfirm('unlink' + m.id);
      }}>{confirm === 'unlink' + m.id ? 'Confirm unlink' : 'Unlink'}</Button>}
      {m.id === v.host ? 'Host' : host ? <>
        {!automatic && !v.sponsors?.includes(m.id) && !v.identity?.owners[m.id] &&
          <Button size="sm" variant="ghost" disabled={busy} onClick={() => void change({kind: 'allowComputers', id: m.id})}>Allow linked computers</Button>}
        <label><CheckBox checked={m.comment} disabled={busy || !!automatic} onChange={(comment) => void change({kind: 'role', id: m.id, comment})} />Can comment</label>
        <Button size="sm" variant="ghost" disabled={busy} onClick={() => {
          if (confirm === m.id) { setConfirm(''); void change({kind: 'remove', id: m.id}); }
          else setConfirm(m.id);
        }}>{confirm === m.id ? 'Confirm removal' : 'Remove'}</Button>
      </> : m.comment ? 'Can comment' : 'Viewer'}
    </Row>;
  }
  return <>
    <div className="ca-team-people">{people(v).map((m) => {
      const devices = computers(v, m.id);
      return devices.length === 1 ? computer(m, false) : <details key={m.id}>
        <summary className="ca-team-row"><Face view={v} id={m.id} presence />
          <div className="ca-team-who"><strong>{m.name}{mine(v, m.id) && ' (you)'}</strong>
            <span>{online(v, m.id) ? 'Online' : 'Offline'} · {devices.length} computers · {count(devices.reduce((n, d) => n + sharing(v, d.id).sessions, 0), 'session')} shared</span></div>
          <Icon name="chevron-down" size={14} /></summary>
        {devices.map((d) => computer(d, true))}
        {host && <p>Automatically added computers follow this person’s permissions. Removing the person removes those computers too.</p>}
        {host && v.replicated && devices.some((d) => d.id !== m.id && !v.automatic?.[d.id]) && <p>Changing comment access unlinks manually linked computers.</p>}
      </details>;
    })}</div>
    {confirm && <div className="ca-team-line">
      <span>{confirm.startsWith('unlink') ? 'Unlinking keeps team access under a separate name.' : Object.values(v.automatic ?? {}).includes(confirm) ? 'Remove this person and their automatically linked computers?' : 'Remove this computer from the team?'}</span>
      <Button size="sm" variant="ghost" onClick={() => setConfirm('')}>Cancel</Button>
    </div>}
  </>;
}

export function TeamMembers(props: Props & {tab?: 'members' | 'sharing' | 'computers'}) {
  const {view: v, change, busy} = props;
  const [confirm, setConfirm] = useState(false);
  const host = v.me === v.host;
  const [invite, setInvite] = useState(false);
  const [tab, setTab] = useState(props.tab ?? 'members');
  const leave = v.waiting ? 'Cancel request' : host ? 'Close team' : 'Leave team';
  const requests = v.identity?.requests.filter((id) => !v.automatic?.[id]).length;
  return <div className="ca-team-members">
    {!v.waiting && <Tabs label="Team settings" idBase="ca-team-options" value={tab} onPick={setTab} tabs={[
      {id: 'members', label: 'Members', count: v.pending.length || null},
      {id: 'sharing', label: 'Sharing'},
      {id: 'computers', label: 'Computers', count: requests || null},
    ]} />}
    <section role="tabpanel" id="ca-team-options-members" hidden={tab !== 'members' && !v.waiting}>
      <div className="ca-team-page">
        <div className="ca-team-line">
          <h2>{v.waiting ? 'Waiting for the host' : people(v).length === 1 ? '1 person' : people(v).length + ' people'}</h2>
          {host && <Button size="sm" icon="plus" className="ca-team-end" aria-pressed={invite} onClick={() => setInvite(!invite)}>Invite person</Button>}
        </div>
        {host && (invite || v.pending.length > 0) && <Invitations {...props} />}
        {!host && v.waiting && <p title={v.me}>Your identity starts with {v.me.slice(0, 12)}. Compare it with the host before approval.</p>}
        {!v.waiting && <MemberList {...props} />}
      </div>
      <footer className="ca-dialog-foot ca-team-foot">
        <span>{confirm ? (host ? (v.replicated ? 'Sharing ends as members reconnect to this computer. ' : 'This ends sharing for everyone. ') : '') + 'Your local team history will be removed. Other members may retain previous messages.'
          : v.replicated && 'Members keep shared work offline. Changes to access take effect as computers reconnect.'}</span>
        {confirm && <Button size="sm" variant="ghost" onClick={() => setConfirm(false)}>Cancel</Button>}
        <Button size="sm" disabled={busy} onClick={() => {
          if (v.waiting || confirm) void change({kind: 'leave'});
          else setConfirm(true);
        }}>{confirm ? 'Confirm' : leave}</Button>
      </footer>
    </section>
    {!v.waiting && <>
      <section role="tabpanel" id="ca-team-options-sharing" hidden={tab !== 'sharing'}><TeamSharing {...props} shown={tab === 'sharing'} /></section>
      <section role="tabpanel" id="ca-team-options-computers" hidden={tab !== 'computers'}><div className="ca-team-page"><MyComputers {...props} /></div></section>
    </>}
  </div>;
}
