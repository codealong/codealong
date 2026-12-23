// The selected lane: where it is, how to open it, its sessions, a line each as a PR's or a todo's
// panel has them (PanelSession.tsx), its PR and its git state.

import { useRef, useState } from 'react';
import { useEditorIcons, withOtherEditors } from '../editors';
import { absolute, ago, count, middleTruncate, tildePath } from '../format';
import { branchLabel } from '../lanes';
import { REUSE_WORDS } from '../reusable';
import type { Board, Lane, Origin, Session, Target, Todo } from '../types';
import { BranchLabel, Button, cx, driftWords, headerMenu, Icon, Kbd, LaneGlyph, PrChip, type PanelBackTo } from './primitives';
import type { StripAction } from './Hotkey';
import { QueueStrip, type Queue } from './SessionPanel';
import { PLACE_CHORDS } from '../mainKeys';
import { PanelSessions, type PlaceActs } from './PanelSession';
import { useDismiss } from './useDismiss';
import { PreviewChip, PreviewSection } from './PreviewBits';
import { TodoGlyph } from './TodoBits';
import { STATUS_WORD } from '../todos';

const ORIGIN_WORD: Record<Origin, string> = {
  main: 'Main worktree',
  script: 'Worktree',
  codex: 'Made by Codex',
  'claude-app': 'Made by Claude',
  scratchpad: 'Made by an agent',
  temp: 'Temporary',
  folder: 'Folder',
  other: 'Worktree',
};

/** A reusable worktree's sessions from before its latest work come last, under words of their own. */
const EARLIER = { of: (s: Session) => !!s.earlier, says: 'Earlier work', title: 'Sessions from before this worktree last took new work: another branch checked out, or its branch reset' };

/** A target's app icon, where it has one (an editor's), else its own. */
function TargetIcon({ target }: { target: Target }) {
  return target.image ? <img className="ca-appicon" src={target.image} alt="" width={16} height={16} /> : <Icon name={target.icon} size={16} />;
}

/** A split button that opens `defaultId` and lists the other targets under its caret. It's filled
 *  (`primary`) where opening is the view's one main action, as in the worktree inspector. A
 *  session's header asks for `secondary`: a near-white fill there was the loudest thing in the
 *  window in dark mode, and the reply box is that panel's main action. */
export function OpenInMenu({
  targets,
  defaultId,
  onOpen,
  size = 'md',
  variant = 'primary',
}: {
  targets: Target[];
  defaultId: string | null;
  onOpen: (id: string) => void;
  size?: 'sm' | 'md';
  variant?: 'primary' | 'secondary';
}) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useDismiss(ref, () => setOpen(false), { when: open });
  const def = targets.find((t) => t.id === defaultId) ?? targets[0];
  if (!def) return null;
  let lastGroup: string | undefined;
  return (
    <div className="ca-openin" ref={ref}>
      <div className="ca-split">
        <button type="button" className={`ca-btn ca-btn--${variant} ca-btn--${size} ca-split-main`} onClick={() => onOpen(def.id)} title={def.detail ?? undefined}>
          <TargetIcon target={def} />
          <span>{def.label}</span>
        </button>
        <button
          type="button"
          className={`ca-btn ca-btn--${variant} ca-btn--${size} ca-split-caret`}
          aria-haspopup="menu"
          aria-expanded={open}
          aria-label="Other ways to open"
          onClick={() => setOpen(!open)}
        >
          <Icon name="chevron-down" size={14} />
        </button>
      </div>
      {open && (
        <div className="ca-menu" role="menu">
          {targets.map((t) => {
            const sep = lastGroup !== undefined && t.group !== lastGroup;
            lastGroup = t.group;
            return (
              <div key={t.id} role="none">
                {sep && <div className="ca-menu-sep" role="separator" />}
                <button
                  type="button"
                  role="menuitem"
                  className={cx('ca-menu-item', t.id === def.id && 'is-on')}
                  disabled={t.disabled}
                  onClick={() => {
                    setOpen(false);
                    onOpen(t.id);
                  }}
                >
                  <TargetIcon target={t} />
                  <span className="ca-menu-label">
                    <span>{t.label}</span>
                    {t.detail && <span className="ca-menu-detail">{t.detail}</span>}
                  </span>
                  {t.kbd && <Kbd keys={t.kbd} />}
                </button>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

interface InspectorProps {
  lane: Lane | null;
  apps: Board['apps'];
  now: number;
  onOpen: (targetId: string) => void;
  /** Opens the new-session sheet at this worktree. */
  onNewSession: () => void;
  /** Todos the worktree or its sessions are linked to. */
  todos?: Todo[];
  onShowTodo?: (todo: Todo) => void;
  /** What its sessions do, as the ones a PR's or a todo's panel lists (PanelSession.tsx). */
  places: PlaceActs;
  /** Right-click on its header: the worktree's menu, as its row has it. */
  onMenu?: () => void;
  /** Right-click on its PR: the PR's menu (open it, copy its link…). */
  onPrMenu?: () => void;
  /** A click on its PR's chip: the PR in PRs. A double-click opens it on GitHub. */
  onShowPr?: () => void;
  /** Drops Review with… for its PR from the button. */
  onReviewPr?: (button: Element) => void;
  /** Opens the sheet that sets where its app opens; this device's worktrees only. */
  onSetPreview?: () => void;
  /** Shown in another panel's place (a session's, a PR's, a todo's): the way back to it, at the
   *  start of its head. */
  back?: PanelBackTo;
  /** Its view's way through what waits on you, which its head's Next (⌘]) goes on with; or why
   *  Next does nothing there (the canvas). */
  queue?: Queue;
  nowhere?: string;
  /** It's the worktree of the row selected, so the window's keys for it (⌘N, ⌘1, ⌘2, ⌘O) are
   *  this one's, and its head says them. */
  keys?: boolean;
}

/** What's commonly done to a worktree, at the head of its panel: a new session in it, a
 *  terminal and the editor there, and its PR on GitHub, each with the window's key for it where
 *  that's the worktree's (`keys`). */
function laneButtons(lane: Lane, apps: Board['apps'], onOpen: (id: string) => void, onNewSession: () => void, keys: boolean): StripAction[] {
  const pr = lane.pr;
  const key = (chord: string) => (keys ? chord : undefined);
  const here = lane.device ? `: ${lane.callsign} is on another device` : '';
  return [
    // On another device's worktree, the quick panel asks which of this Mac's to start in.
    { label: 'New session', headIcon: 'plus', inHead: 'main', chord: key(PLACE_CHORDS.newSession), title: lane.device ? `New session: ${lane.callsign} is on another device, so the quick panel asks where here` : 'New session here', run: onNewSession },
    { label: 'Terminal', headIcon: 'terminal', chord: key(PLACE_CHORDS.terminal), title: `New ${apps.terminal} terminal here${here}`, run: lane.device ? undefined : () => onOpen('l|terminal') },
    { label: 'Editor', headIcon: 'code', chord: key(PLACE_CHORDS.editor), title: `Open in ${apps.editor}${here}`, run: lane.device ? undefined : () => onOpen('l|editor') },
    { label: 'GitHub', headIcon: 'brand-github', chord: key(PLACE_CHORDS.github), title: pr ? `Open #${pr.number} on GitHub` : 'It has no PR', run: pr ? () => onOpen('p|github') : undefined },
  ];
}

export function Inspector({ lane, apps, now, onOpen, onNewSession, todos, onShowTodo, places, onMenu, onPrMenu, onShowPr, onReviewPr, onSetPreview, back, queue, nowhere, keys = false }: InspectorProps) {
  const icons = useEditorIcons(apps);
  if (!lane) {
    return (
      <aside className="ca-insp ca-insp--empty">
        <p>Select a lane to see its sessions, PR and git state.</p>
      </aside>
    );
  }
  const g = lane.git;
  const pr = lane.pr;
  const branch = branchLabel(lane);
  return (
    <aside className="ca-insp ca-laneinsp" aria-label={`${lane.callsign} details`}>
      <QueueStrip queue={queue} hotkeys={{ nowhere }} buttons={laneButtons(lane, apps, onOpen, onNewSession, keys)} of="this worktree" back={back} head={{
        mark: <LaneGlyph lane={lane} />,
        name: (
          <h3 className="ca-insp-call" title={lane.callsign}>
            {lane.callsign}
          </h3>
        ),
        onMenu: onMenu && (() => onMenu()),
        menuTitle: 'Its menu, as its heading has it',
      }} />
      <div className="ca-insp-body">
      <header onContextMenu={headerMenu(onMenu)}>
        <div className="ca-insp-title">
          <span className="ca-tag">{ORIGIN_WORD[lane.origin]}</span>
          {lane.reuse && (
            <span className={cx('ca-tag', 'ca-insp-reuse', lane.reuse === 'free' && 'is-ready')} title={REUSE_WORDS[lane.reuse]}>
              <Icon name="repeat" size={11} />
              Reusable
            </span>
          )}
        </div>
        <button type="button" className="ca-insp-path" title={`Reveal ${lane.path} in Finder`} onClick={() => onOpen('l|finder')}>
          <Icon name="folder" size={12} />
          <span>{middleTruncate(tildePath(lane.path), 48)}</span>
        </button>
        {lane.preview && (
          <div className="ca-insp-preview">
            <PreviewChip preview={lane.preview} now={now} onOpen={() => onOpen('l|preview')} />
          </div>
        )}
        {branch && (
          <div className="ca-insp-branch">
            <BranchLabel branch={branch} ahead={g?.ahead} behind={g?.behind} dirty={g?.dirty} />
          </div>
        )}
      </header>
      <div className="ca-insp-actions">
        {/* A new session, a terminal, the editor and GitHub are the head's. */}
        <OpenInMenu targets={withOtherEditors(lane.targets, apps, icons)} defaultId={lane.defaultTarget} onOpen={onOpen} />
        {!lane.preview && onSetPreview && !lane.device && <Button icon="world" title="Set preview URL…" aria-label="Set preview URL" onClick={onSetPreview} />}
      </div>
      {todos && todos.length > 0 && (
        <section className="ca-insp-sec">
          <h4 className="ca-label">Todos · {todos.length}</h4>
          <div className="ca-insp-todos">
            {todos.map((t) => (
              <button key={t.id} type="button" className="ca-insp-todo" title="Show it in Todo" onClick={() => onShowTodo?.(t)}>
                <TodoGlyph status={t.status} />
                <span className="ca-insp-todo-title">{t.title || 'Untitled'}</span>
                <span className="ca-meta">{STATUS_WORD[t.status]}</span>
              </button>
            ))}
          </div>
        </section>
      )}
      <PreviewSection lane={lane} now={now} onOpen={() => onOpen('l|preview')} onEdit={() => onSetPreview?.()} />
      <section className="ca-insp-sec">
        <h4 className="ca-label">Sessions · {lane.sessions.length}</h4>
        {lane.sessions.length === 0 ? (
          <p className="ca-empty">No agent has worked here in the last 14 days.</p>
        ) : (
          <PanelSessions {...places} key={lane.id} places={[{ lane, sessions: lane.sessions }]} label="Its sessions" now={now} home={lane.id} apart={EARLIER} />
        )}
      </section>
      {pr && (
        <section className="ca-insp-sec">
          <h4 className="ca-label">Pull request</h4>
          <div
            className="ca-prcard"
            onContextMenu={
              onPrMenu
                ? (e) => {
                    e.preventDefault();
                    onPrMenu();
                  }
                : undefined
            }
          >
            <div className="ca-prcard-top">
              <PrChip pr={pr} onShow={onShowPr} onOpen={() => onOpen('p|github')} />
              <span className="ca-meta" title={absolute(pr.updatedAt)}>
                updated {ago(pr.updatedAt, now)}
              </span>
            </div>
            <div className="ca-prcard-title">{pr.title}</div>
            <div className="ca-prcard-checks">
              {pr.checks.failed > 0 && (
                <span className="ca-checks is-fail" title={pr.checks.failing.join(', ')}>
                  <Icon name="x" size={12} stroke={2.25} />
                  {pr.checks.failed} failing
                </span>
              )}
              {pr.checks.pending > 0 && (
                <span className="ca-checks is-pending">
                  <Icon name="circle-dashed" size={12} stroke={2} />
                  {pr.checks.pending} running
                </span>
              )}
              <span className="ca-checks is-pass">
                <Icon name="check" size={12} stroke={2.25} />
                {pr.checks.passed} passed
              </span>
              {pr.checks.skipped > 0 && <span className="ca-meta">{pr.checks.skipped} skipped</span>}
            </div>
            {pr.checks.failing.length > 0 && (
              <div className="ca-prcard-failing">
                {pr.checks.failing.slice(0, 6).map((name) => (
                  <code key={name} className="ca-ic">
                    {name}
                  </code>
                ))}
              </div>
            )}
            <div className="ca-prcard-actions">
              <Button variant="ghost" size="sm" icon="external" onClick={() => onOpen('p|github')}>
                Open in GitHub
              </Button>
              {onReviewPr && (
                <Button variant="ghost" size="sm" icon="eye" onClick={(e) => onReviewPr(e.currentTarget)}>
                  Review with…
                </Button>
              )}
            </div>
          </div>
        </section>
      )}
      {g && (
        <section className="ca-insp-sec">
          <h4 className="ca-label">Git</h4>
          <dl className="ca-kv">
            <dt>Upstream</dt>
            <dd className="ca-code">{g.upstream ?? 'None'}</dd>
            <dt>Uncommitted</dt>
            <dd>{g.dirty ? count(g.dirty, 'file') : 'Clean'}</dd>
            {g.base && g.baseAhead != null && g.baseBehind != null && (
              <>
                <dt>Base</dt>
                <dd title={driftWords(g) ?? `Has the same commits as ${g.base}`}>
                  <span className="ca-code">{g.base}</span> · {g.baseAhead === 0 && g.baseBehind === 0 ? 'same commits' : `${g.baseAhead.toLocaleString('en-US')} ahead, ${g.baseBehind.toLocaleString('en-US')} behind`}
                </dd>
              </>
            )}
            {g.added != null && (
              <>
                <dt>Against base</dt>
                <dd>
                  +{g.added.toLocaleString('en-US')} −{(g.removed ?? 0).toLocaleString('en-US')}
                </dd>
              </>
            )}
            <dt>Last commit</dt>
            <dd title={g.lastCommit ?? undefined}>
              {g.lastCommit ? `${g.lastCommit}${g.lastCommitAt ? ` · ${ago(g.lastCommitAt, now)}` : ''}` : 'None'}
            </dd>
          </dl>
        </section>
      )}
      </div>
    </aside>
  );
}
