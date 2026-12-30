// Team settings › Sharing: what this computer shares with the project's team. The choices are on
// the left and, beside them, what teammates see with the choices as they stand, so a tick shows
// what it lets out before anything goes. Nothing changes until the button at the foot, which says
// what it would change and approves the very repositories listed (`SharePreview.scope`).
import { useEffect, useId, useMemo, useState } from 'react';
import { teamPreview } from '../api';
import { count } from '../format';
import { errorText } from '../report';
import { mine, people } from '../team';
import { standIn } from '../teamPrs';
import { AGENTS_MAY, canShareAll, changeSaid, inEffect, levelOf, LEVELS, levelSays, newRepos, NOTHING, SEES, seenRepos, seenStatus, USUAL, type Choice, type SeenRepo, type SeenSession } from '../teamSharing';
import type { PublishOptions, SharedWorktree, ShareLevel, SharePreview, TeamView } from '../types';
import { Button, CheckBox, cx, Icon, PrChip, Seg, SessionEmblem, StatusGlyph } from './primitives';
import { Face, type RoomProps } from './ProjectTeam';
import { TodoGlyph } from './TodoBits';

type Props = Pick<RoomProps, 'project' | 'view' | 'change' | 'busy'> & {
  /** Its tab is the one open: what teammates would see is read only then. */
  shown: boolean;
};

/** What `options` would share now, read each time they change and again after `round`. The last one
 *  stays up until the next is in; `current` says it's of these options, which is what approving
 *  takes. */
function useShared(project: string, options: PublishOptions, shown: boolean, round: number) {
  const key = `${round} ${JSON.stringify(options)}`;
  const [got, setGot] = useState<{ key: string; preview: SharePreview }>();
  const [failed, setFailed] = useState<{ key: string; why: string }>();
  const [again, setAgain] = useState(0);
  useEffect(() => {
    if (!shown || !options.activity) return;
    let live = true;
    teamPreview(project, options).then(
      (preview) => live && setGot({ key, preview }),
      (e: unknown) => live && setFailed({ key, why: errorText(e) }),
    );
    return () => {
      live = false;
    };
  }, [project, options, shown, key, again]);
  return {
    preview: got?.preview,
    current: got?.key === key,
    error: got?.key !== key && failed?.key === key ? failed.why : null,
    retry: () => {
      setFailed(undefined);
      setAgain((n) => n + 1);
    },
  };
}

/** A choice in a team's settings: its box, its label, and what it means under that. */
export function ShareOption({ on, disabled, under = false, label, says, onChange }: { on: boolean; disabled: boolean; under?: boolean; label: string; says?: string; onChange: (on: boolean) => void }) {
  return (
    <label className={cx('ca-share-option', under && 'is-under', disabled && 'is-off')}>
      <CheckBox checked={on} disabled={disabled} onChange={onChange} />
      <span>{label}</span>
      {says && <small>{says}</small>}
    </label>
  );
}

/** One that's shared by how much of it. Picking the level that's on says it for the first time where
 *  it was only carried over (`botsAsBefore`). */
function ShareAmount({ level, disabled, label, says, titles, everything, onPick }: { level: ShareLevel; disabled: boolean; label: string; says: string; titles: boolean; everything: boolean; onPick: (level: ShareLevel) => void }) {
  const id = useId();
  return (
    <div className={cx('ca-share-option', 'is-amount', disabled && 'is-off')}>
      <span id={id}>{label}</span>
      <Seg<ShareLevel> look="text" labelledBy={id} value={level} disabled={disabled} onPick={onPick} options={[
        { id: 'off', label: 'Nothing' },
        { id: 'titles', label: 'Titles', disabled: !titles, title: titles ? undefined : 'Goes with session titles' },
        { id: 'all', label: 'Everything', disabled: !everything },
      ]} />
      <small>{says}</small>
    </div>
  );
}

function PullChip({ project, tree }: { project: string; tree: SharedWorktree }) {
  const { pr } = tree;
  if (!pr) return null;
  const { state, passed, failed, pending } = pr;
  const known = standIn(project, tree.repo, pr.number);
  return <PrChip compact titled={false} pr={{ ...known, state, checks: { ...known.checks, passed, failed, pending } }} />;
}

function SeenRow({ project, seen, fresh, closed }: { project: string; seen: SeenSession; fresh: boolean; closed: boolean }) {
  const { session: s, tree } = seen;
  return (
    <li className={cx('ca-share-row', seen.helper && 'is-helper')}>
      <StatusGlyph status={seenStatus(s.status)} />
      <span className="ca-share-title">
        <SessionEmblem emblem={s.emblem} of={s.id} size={14} />
        <strong className={s.title ? undefined : 'is-untitled'}>{s.title || 'Shared session'}</strong>
        {fresh && <em>New</em>}
      </span>
      {(seen.elsewhere || closed) && <span className="ca-share-where">
        {seen.elsewhere && <><code>{tree.branch || 'Detached'}</code><PullChip project={project} tree={tree} /></>}
        {closed && <span title="Teammates see its title, branch, PR and status. Its conversation never opens."><Icon name="lock" size={11} />Title only</span>}
      </span>}
    </li>
  );
}

function Repo({ project, of, isNew, known, closes }: { project: string; of: SeenRepo; isNew: boolean; known: ReadonlySet<string> | null; closes: boolean }) {
  return (
    <section className="ca-share-repo">
      <h4><Icon name="folder" size={13} /><span title={of.repo}>{of.repo}</span>{isNew && <em>New</em>}</h4>
      {of.sessions.length > 0 && <ul>
        {of.sessions.map((s) => <SeenRow key={s.session.id} project={project} seen={s} fresh={!isNew && !!known && !known.has(s.session.id)} closed={closes && !s.session.conversation} />)}
      </ul>}
      {of.rest.length > 0 && <details>
        <summary><Icon name="chevron-right" size={12} />{count(of.rest.length, of.sessions.length ? 'more worktree' : 'worktree')} with no sessions</summary>
        <ul>
          {of.rest.map((w) => <li key={w.id} className="ca-share-where"><code>{w.branch || 'Detached'}</code><PullChip project={project} tree={w} /></li>)}
        </ul>
      </details>}
    </section>
  );
}

/** What teammates see with the choices as they stand. */
function Seen({ project, view: v, preview, options, repos, stale }: { project: string; view: TeamView; preview: SharePreview; options: PublishOptions; repos: string[]; stale: boolean }) {
  const { feed } = preview;
  const seen = useMemo(() => seenRepos(feed), [feed]);
  // Marked new only beside what's shared already: with nothing shared, all of it is.
  const own = v.options.activity ? v.active.find((a) => a.member === v.me)?.feed : undefined;
  const known = own ? new Set(own.worktrees.flatMap((w) => w.sessions.map((s) => s.id))) : null;
  const sessions = seen.reduce((n, r) => n + r.sessions.length, 0);
  return (
    <div className={cx('ca-share-list', stale && 'is-stale')} aria-busy={stale}>
      <p>{[count(sessions, 'session'), count(feed.worktrees.length, 'worktree'), options.todos && count(feed.todos.length, 'todo'), !!v.dashboards && count(v.dashboards, 'dashboard')].filter(Boolean).join(' · ')}</p>
      {seen.map((r) => <Repo key={r.repo} project={project} of={r} isNew={repos.includes(r.repo)} known={known} closes={options.conversations} />)}
      {feed.todos.length > 0 && <section className="ca-share-repo">
        <h4><Icon name="list-check" size={13} /><span>Todos</span></h4>
        <ul>
          {feed.todos.map((t) => <li key={t.id} className={cx('ca-share-row', t.done && 'is-done')}><TodoGlyph status={t.done ? 'done' : 'todo'} /><span className="ca-share-title"><span>{t.title}</span></span></li>)}
        </ul>
      </section>}
    </div>
  );
}

export function TeamSharing({ project, view: v, change, busy, shown }: Props) {
  // Only what you changed is held here: the rest is as this computer shares it now, which a repo's
  // suggestion taken elsewhere changes too (teamfile.rs `agents_ask`).
  const [picked, setPicked] = useState<Partial<PublishOptions>>({});
  const [round, setRound] = useState(0);
  const head = useId();
  const was = useMemo(() => inEffect(v.options), [v.options]);
  const next = useMemo(() => inEffect({ ...was, ...picked }), [was, picked]);
  const { preview, current, error, retry } = useShared(project, next, shown, round);
  const own = v.active.find((a) => a.member === v.me)?.feed;
  const repos = useMemo(() => (preview && was.activity && next.activity ? newRepos(preview.feed, own) : []), [preview, was, next, own]);
  const said = changeSaid(was, next, repos);
  // A repository that waits is no change of yours to cancel.
  const changed = !!changeSaid(was, next, []);
  // Dashboards are shared one by one from their own menus, with or without the rest.
  const shares = was.activity || !!v.dashboards;
  const boundaries = v.boundaries ?? [];
  const others = people(v).filter((m) => !mine(v, m.id));
  const pick = (of: Choice, on: boolean) => setPicked((p) => ({ ...p, [of]: on }));
  async function publish(options: PublishOptions, scope: string) {
    if ((await change({ kind: 'publish', options, scope })) !== false) setPicked({});
    // Turned down, it's because the repositories changed while this was open: read them again.
    setRound((n) => n + 1);
  }
  const suggested = next.activity && !next.agentAsks && v.askingSuggested?.length ? ` Suggested by the team settings of ${v.askingSuggested.join(', ')}.` : '';
  const rows = (of: typeof SEES | typeof AGENTS_MAY) => of.map((c) => (
    <ShareOption key={c.of} label={c.label} says={c.of === 'agentAsks' ? c.says + suggested : c.says} on={!!next[c.of]} under={!!c.under} disabled={busy || !next.activity || (!!c.under && !next[c.under])} onChange={(on) => pick(c.of, on)} />
  ));
  return (
    <div className="ca-share">
      <div className="ca-share-panes">
        <div className="ca-share-choices">
          <ShareOption label="Share my work from this computer" says="Repositories, branches, PRs with their checks, and how each session stands. Teammates’ agents can read it, titles too." on={next.activity} disabled={busy} onChange={(on) => pick('activity', on)} />
          <fieldset><legend className="ca-label">Teammates also see</legend>
            {rows(SEES)}
            {/* Accounts are protected by a boundary: with none, there's nothing to choose. */}
            {LEVELS.filter(({ of }) => of === 'bots' || boundaries.length > 0 || levelOf(was, of) !== 'off' || levelOf(next, of) !== 'off').map(({ of, label }) => (
              <ShareAmount key={of} label={label} says={levelSays(next, of, boundaries)} level={levelOf(next, of)} titles={next.titles} everything={canShareAll(of, boundaries)}
                disabled={busy || !next.activity} onPick={(level) => setPicked((p) => ({ ...p, [of]: level }))} />
            ))}
          </fieldset>
          <fieldset><legend className="ca-label">Your agents can</legend>{rows(AGENTS_MAY)}</fieldset>
        </div>
        <section className="ca-share-seen" aria-labelledby={head}>
          <header>
            <h3 id={head}>What teammates see</h3>
            <span>{others.slice(0, 5).map((m) => <Face key={m.id} view={v} id={m.id} />)}</span>
          </header>
          {!next.activity ? <div className="ca-share-none">
            {/* Stopping the work stops the dashboards too (sharing/team.rs `share_nothing`). */}
            <p>{!was.activity && v.dashboards ? `${count(v.dashboards, 'dashboard')}, each shared from its own menu in Dashboards.` : 'Nothing from this computer.'}</p>
            {!was.activity && <Button size="sm" disabled={busy} onClick={() => setPicked(USUAL)}>Preview sharing sessions</Button>}
          </div> : error ? <div className="ca-share-none">
            <p role="alert">{error}</p>
            <Button size="sm" onClick={retry}>Try again</Button>
          </div> : preview ? <>
            <Seen project={project} view={v} preview={preview} options={next} repos={repos} stale={!current} />
            <p className="ca-share-later">New work in these repositories is shared as it starts. A repository the project adds later waits for you here.</p>
          </> : <div className="ca-share-none"><p>Reading…</p></div>}
        </section>
      </div>
      <footer className="ca-dialog-foot ca-team-foot">
        <span role="status">{said ?? (was.activity ? `Sharing with ${others.length ? count(others.length, 'teammate') : 'whoever joins'}` : v.dashboards ? `Sharing ${count(v.dashboards, 'dashboard')}` : 'Not sharing')}</span>
        {changed ? <Button size="sm" variant="ghost" disabled={busy} onClick={() => setPicked({})}>Cancel</Button>
          : shares && <Button size="sm" disabled={busy} onClick={() => void publish(NOTHING, '')}>Stop sharing</Button>}
        {said && <Button size="sm" variant="primary" disabled={busy || (next.activity && !current)} onClick={() => void (next.activity && preview ? publish(next, preview.scope) : publish(NOTHING, ''))}>
          {was.activity ? 'Update sharing' : 'Share with this team'}
        </Button>}
      </footer>
    </div>
  );
}
