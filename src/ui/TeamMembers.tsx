// Invitations grant a place in this project. Publishing from this Mac is always a
// separate decision. The preview also pins the set of repositories the user reviewed.
import { useState } from 'react';
import { teamPreview } from '../api';
import { copyText } from '../clipboard';
import type { PublishOptions, SharePreview } from '../types';
import { Button, CheckBox, Row, Seg } from './primitives';
import type { RoomProps } from './ProjectTeam';

type Props = Pick<RoomProps, 'project' | 'view' | 'change' | 'busy'>;

export function JoinTeam({ change, busy }: Pick<Props, 'change' | 'busy'>) {
  const [mode, setMode] = useState<'create' | 'join'>('create');
  const [replicate, setReplicate] = useState(false);
  const [name, setName] = useState('');
  const [code, setCode] = useState('');
  return <form className="ca-team-page ca-team-start" onSubmit={(e) => {
    e.preventDefault();
    void change(mode === 'join' ? { kind: 'join', name, code } : { kind: replicate ? 'createReplicated' : 'create', name });
  }}>
    <h2>Work together in this project</h2>
    <p>See shared sessions, discuss a turn and message each other. Only the person running an agent can direct it.</p>
    <Seg label="Set up a team" options={[{ id: 'create', label: 'Start a team' }, { id: 'join', label: 'Join with a code' }]} value={mode} onPick={setMode} />
    <label>Your name<input autoComplete="off" required value={name} onChange={(e) => setName(e.target.value)} /></label>
    {mode === 'join' ? <>
      <label>Invitation code<input autoComplete="off" spellCheck={false} required value={code} onChange={(e) => setCode(e.target.value)} /></label>
      <p>This connects your current project to the team. Ask the host to approve your request.</p>
    </> : <label><CheckBox checked={replicate} onChange={setReplicate} />Keep shared work available offline</label>}
    {(mode === 'create' ? replicate : code.trim().startsWith('cap2.')) ?
      <p>Members keep copies of shared activity and discussions. Access changes take effect as computers reconnect. Conversations still open directly from their owner.</p>
      : mode === 'create' && <p>This Mac hosts the team. Keep it online for live updates and channel delivery.</p>}
    <Button type="submit" variant="primary" disabled={busy || !name.trim() || (mode === 'join' && !code.trim())}>
      {mode === 'create' ? 'Start team' : 'Request access'}
    </Button>
  </form>;
}

function Publish({ project, view: v, change, busy }: Props) {
  const [opts, setOpts] = useState(v.options);
  const [preview, setPreview] = useState<SharePreview>();
  const [error, setError] = useState('');
  const [checking, setChecking] = useState(false);
  function option(field: keyof PublishOptions, label: string) {
    return <label key={field}><CheckBox checked={opts[field]} disabled={checking} onChange={(on) => {
      setPreview(undefined);
      setOpts({ ...opts, [field]: on });
    }} />{label}</label>;
  }
  const off = { activity: false, titles: false, todos: false, conversations: false };
  return <div className="ca-team-group">
    <h2>Share from this Mac · {v.options.activity ? 'On' : 'Off'}</h2>
    <p>Everyone in this project can see shared work, including future activity in the repositories you approve.</p>
    {option('activity', 'Repositories, branches, PR checks and session status')}
    {opts.activity && <>
      {option('titles', 'Session titles')}
      {option('conversations', 'Prompt and agent text, including earlier turns')}
      {option('todos', 'Project todo titles and completion, including unlinked todos')}
      {opts.conversations && <p className="ca-team-callout">Conversation text may contain secrets or code. People can keep copies after you stop sharing.</p>}
    </>}
    <div className="ca-team-line">
      {opts.activity && <Button size="sm" disabled={checking || busy} onClick={async () => {
        setError('');
        setChecking(true);
        try { setPreview(await teamPreview(project, opts)); }
        catch (e) { setError(String(e)); }
        finally { setChecking(false); }
      }}>Preview sharing</Button>}
      {v.options.activity && <Button size="sm" disabled={busy || checking} onClick={async () => {
        if (await change({kind: 'publish', options: off, scope: ''}) !== false) {
          setOpts(off);
          setPreview(undefined);
        }
      }}>Stop sharing my work</Button>}
    </div>
    {error && <p role="alert">{error}</p>}
    {preview && <>
      <h3>Visible now · {preview.feed.worktrees.length} worktrees · {preview.feed.todos.length} todos</h3>
      <div className="ca-team-preview">
        {preview.feed.worktrees.map((w) => <div key={w.id}>
          <strong>{w.repo}</strong> · {w.branch || 'Detached'} {w.pr && '#' + w.pr.number}
          {w.sessions.map((s) => <p key={s.id}>{s.title || 'Session ' + s.id.slice(0, 6)} · {s.status}{s.conversation && ' · Conversation available'}</p>)}
        </div>)}
        {preview.feed.todos.map((t) => <p key={t.id}>{t.title}</p>)}
      </div>
      <Button variant="primary" disabled={busy || checking} onClick={async () => {
        if (await change({ kind: 'publish', options: opts, scope: preview.scope }) !== false) setPreview(undefined);
      }}>Share with this team</Button>
    </>}
  </div>;
}

function Invitations({ view: v, change, busy }: Props) {
  const [comment, setComment] = useState(false);
  const [code, setCode] = useState('');
  const [copied, setCopied] = useState(false);
  return <div className="ca-team-group">
    <h2>Invite a teammate</h2>
    <p>Viewers can read shared work, chat in channels and send private messages. New members can read earlier project discussions.</p>
    <label><CheckBox checked={comment} onChange={(on) => { setComment(on); setCode(''); }} />Also allow session and PR comments</label>
    <div className="ca-team-line">
      <Button variant="primary" size="sm" disabled={busy} onClick={async () => {
        const data = await change({ kind: 'invite', comment });
        if (data) { setCode(data); setCopied(false); }
      }}>{code ? 'Replace code' : 'Create invitation'}</Button>
      {code && <><input readOnly aria-label="Invitation code" value={code} onFocus={(e) => e.target.select()} />
        <Button size="sm" onClick={async () => setCopied(await copyText(code))}>{copied ? 'Copied' : 'Copy code'}</Button></>}
    </div>
    {code && <p>Send privately. One use, valid for 10 minutes. After they request access, you have 30 minutes to check their identity and approve.</p>}
    {v.pending.map((m) => <Row key={m.id} className="ca-team-row">
      <strong>{m.name} · {m.comment ? 'Can comment' : 'Viewer'}</strong>
      <span title={m.id}>{m.id.slice(0, 12)}</span>
      <Button size="sm" disabled={busy} onClick={() => void change({kind: 'admit', id: m.id, allow: false})}>Decline</Button>
      <Button size="sm" variant="primary" disabled={busy} onClick={() => void change({kind: 'admit', id: m.id, allow: true})}>Approve</Button>
    </Row>)}
  </div>;
}

export function TeamMembers(props: Props) {
  const {view: v, change, busy} = props;
  const [confirm, setConfirm] = useState('');
  const host = v.me === v.host;
  const leave = v.waiting ? 'Cancel request' : host ? 'Close team' : 'Leave team';
  return <section className="ca-team-page">
    <h2>{v.waiting ? 'Waiting for the host' : 'Members'}</h2>
    {v.replicated && <p>Members keep shared work offline. Changes to access take effect as computers reconnect.</p>}
    {!host && <p title={v.me}>Your identity starts with {v.me.slice(0, 12)}. Compare it with the host before approval.</p>}
    {!v.waiting && <>
      {v.members.map((m) => <Row className="ca-team-row" key={m.id}>
        <strong title={m.id}>{m.name}{m.id === v.me && ' (you)'}</strong>
        <span>{v.active.some((a) => a.member === m.id) ? 'Online' : 'Offline'}</span>
        {m.id === v.host ? 'Host' : host ? <>
          <label><CheckBox checked={m.comment} disabled={busy} onChange={(comment) => void change({kind: 'role', id: m.id, comment})} />Can comment</label>
          <Button size="sm" disabled={busy} onClick={() => {
            if (confirm === m.id) void change({kind: 'remove', id: m.id});
            else setConfirm(m.id);
          }}>{confirm === m.id ? 'Confirm removal' : 'Remove'}</Button>
        </> : m.comment ? 'Can comment' : 'Viewer'}
      </Row>)}
      {host && <Invitations {...props} />}
      <Publish {...props} />
    </>}
    {confirm === 'leave' && <p>{host ? (v.replicated ? 'Sharing ends as members reconnect to this computer. ' : 'This ends sharing for everyone. ') : ''}Your local team history will be removed. Other members may retain previous messages.</p>}
    <div className="ca-team-line"><Button size="sm" disabled={busy} onClick={() => {
      if (v.waiting || confirm === 'leave') void change({kind: 'leave'});
      else setConfirm('leave');
    }}>{confirm === 'leave' ? 'Confirm' : leave}</Button>
      {confirm && <Button size="sm" variant="ghost" onClick={() => setConfirm('')}>Cancel</Button>}</div>
  </section>;
}
