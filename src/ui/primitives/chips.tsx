// Chips, git branch/drift badges, and PR status chips.

import type { DOMAttributes, MouseEvent as ReactMouseEvent, ReactNode } from 'react';
import { createContext, useContext, useRef } from 'react';
import { CLICK_WAIT_MS } from '../../bar';
import { deviceLabel } from '../../devices';
import { middleTruncate } from '../../format';
import { HARNESS_WORD, sessionPlace } from '../../harness';
import { archivedShows, branchLabel } from '../../lanes';
import { chipShade, chipWord, prPills, reviewMark } from '../../prStatus';
import { repoChipParts, worktreeChipParts } from '../../rowSignal';
import type { GitInfo, Lane, Pr, PrItem, Session } from '../../types';
import { ProjectIcon, ProjectPrefix, ProjectShown, useProjectAvatar } from '../ProjectSaid';
import { cx, Icon, PR_ICON, SessionEmblem, SessionGlyph, STATUS_WORD, SURFACE_ICON } from './glyphs';

/** A click waiting to see whether a second comes (`chipHandlers`' `twice`). */
export type ClickWait = { current: ReturnType<typeof setTimeout> | null };

/** What a chip that does something answers to, by where it is. On a list's row (`inRow`) a
 *  click is the row's, which it selects, so a double-click does the chip's thing, in place of
 *  the row's own. Anywhere else the chip is a button: a click does its thing and nothing of
 *  what it's on (a card that takes clicks, a row that selects), once, however many clicks came
 *  in a run, so a double-click that lands on it doesn't do it twice. A chip with `twice` is a
 *  button on a row too: a click waits `CLICK_WAIT_MS` for a second, as the bar's pills do, and
 *  then does its thing, or with the second does `twice` instead, without the first click's doing
 *  showing first (a PR's chip: one click shows it in Codealong, two open it on GitHub). */
export function chipHandlers(act: (() => void) | undefined, inRow: boolean, twice?: { run: () => void; wait: ClickWait }): { onMouseDown?: (e: Pick<ReactMouseEvent, 'stopPropagation'>) => void; onClick?: (e: Pick<ReactMouseEvent, 'stopPropagation' | 'detail'>) => void; onDoubleClick?: (e: Pick<ReactMouseEvent, 'stopPropagation'>) => void } {
  if (!act) return {};
  if (twice) {
    const { run, wait } = twice;
    return {
      onMouseDown: (e) => e.stopPropagation(),
      onDoubleClick: (e) => e.stopPropagation(),
      onClick: (e) => {
        e.stopPropagation();
        if (wait.current != null) clearTimeout(wait.current);
        wait.current = null;
        // The second click of a run is the double-click, and a third is neither. A key's click
        // (`detail` 0) has no second coming, so it acts at once.
        if (e.detail === 2) run();
        else if (e.detail === 0) act();
        else if (e.detail === 1)
          wait.current = setTimeout(() => {
            wait.current = null;
            act();
          }, CLICK_WAIT_MS);
      },
    };
  }
  if (inRow) {
    return {
      onDoubleClick: (e) => {
        e.stopPropagation();
        act();
      },
    };
  }
  return {
    onMouseDown: (e) => e.stopPropagation(),
    onDoubleClick: (e) => e.stopPropagation(),
    // WebKit counts a run's clicks in `detail`: the second of a double-click is 2. A key's is 0.
    onClick: (e) => {
      e.stopPropagation();
      if (e.detail < 2) act();
    },
  };
}

/** The classes of the three chips that are drawn alike but named apart in the styles. */
const CHIP_CLASS = { chip: 'ca-chip', label: 'ca-labelchip', pr: 'ca-pr' } as const;

interface ChipProps {
  /** Which styles it takes: a chip's (the default), a todo label's, or a PR's. */
  kind?: keyof typeof CHIP_CLASS;
  className?: string;
  /** Its tooltip. With `does`, a chip that acts ends it with how: "… Click to open it on GitHub." */
  title?: string;
  /** What `act` does, in the tooltip's words: `open it on GitHub`. */
  does?: string;
  /** What a click on it does, or on a list's row (`inRow`) a double-click: see `chipHandlers`. */
  act?: () => void;
  inRow?: boolean;
  /** What a double-click does in place of `act`, which a click then waits to do, and its words
   *  for the tooltip: `open it on GitHub`. See `chipHandlers`. */
  twice?: { run: () => void; does: string };
  /** A right-click on it shows its own menu, in place of the menu of the row it's on. */
  onMenu?: () => void;
  /** A small ✕ at its end, which takes it away: on a chip that doesn't act itself. */
  remove?: { label: string; title?: string; run: () => void };
  /** Its name for a screen reader, where it has no tooltip to say it (a list shows instead). */
  label?: string;
  /** A chip whose click shows a list: whether it's up. */
  expanded?: boolean;
  /** What the pointer resting on it does: a session's chip in a panel shows it in the peek
   *  (PanelSession.tsx `usePeekOnHover`). */
  hover?: HoverHandlers;
  children?: ReactNode;
}

/** The pointer's coming, going and pressing, for something that answers a hover. */
export type HoverHandlers = Pick<DOMAttributes<HTMLElement>, 'onPointerEnter' | 'onPointerLeave' | 'onPointerDown'>;

/** A chip: one shape and size wherever it shows, and one answer to clicks (`chipHandlers`). The
 *  named chips below and in TodoBits.tsx say what's in one; anything else a row labels goes
 *  through this too, with its own class for its fill. */
export function Chip({ kind = 'chip', className, title, does, act, inRow = false, twice, onMenu, remove, label, expanded, hover, children }: ChipProps) {
  const base = CHIP_CLASS[kind];
  const wait = useRef<ReturnType<typeof setTimeout> | null>(null);
  const tip =
    title && act && does
      ? twice
        ? `${title}. Click to ${does}, double-click to ${twice.does}.`
        : `${title}. ${inRow ? 'Double-click' : 'Click'} to ${does}.`
      : title;
  const onContextMenu = onMenu
    ? (e: ReactMouseEvent) => {
        e.preventDefault();
        e.stopPropagation();
        onMenu();
      }
    : undefined;
  const inner = (
    <>
      {children}
      {remove && (
        <button type="button" aria-label={remove.label} title={remove.title} onClick={remove.run}>
          <Icon name="x" size={10} stroke={2.25} />
        </button>
      )}
    </>
  );
  if (!act || (inRow && !twice)) {
    return (
      <span className={cx(base, className)} title={tip} onContextMenu={onContextMenu} {...hover} {...chipHandlers(act, inRow)}>
        {inner}
      </span>
    );
  }
  return (
    <button
      type="button"
      className={cx(base, `${base}--button`, className)}
      title={tip}
      aria-label={label}
      aria-haspopup={expanded === undefined ? undefined : 'menu'}
      aria-expanded={expanded}
      onContextMenu={onContextMenu}
      {...hover}
      {...chipHandlers(act, false, twice && { run: twice.run, wait })}
    >
      {inner}
    </button>
  );
}

/** How many more there are than the chips a row shows, with their names on hover: `+3`. */
export function MoreChip({ names, className }: { names: string[]; className?: string }) {
  if (names.length === 0) return null;
  return (
    <span className={cx('ca-chip', 'ca-chip--more', className)} title={names.join('\n')}>
      +{names.length}
    </span>
  );
}

/** A session's account and where it runs. With `onOpen`, a click opens it where it runs; with
 *  `inRow` too, it's on a list's row, where a click selects the row, so a double-click opens it.
 *  A panel that lists it (PanelSession.tsx `PanelPlaces`) shows it instead (`onShow`), with its
 *  menu on a right-click, the peek on a hover in the main window (`hover`), and says more of it
 *  in its tooltip (`detail`).
 *  `named` says its title instead, with the account on hover, where the chip stands for the
 *  session: on a PR's or a todo's row and in their panels, where nothing else names it. */
export function HarnessChip({ session, withStatus = true, named = false, onOpen, onShow, onMenu, hover, inRow = false, className, detail, children }: { session: Session; withStatus?: boolean; named?: boolean; onOpen?: () => void; onShow?: () => void; onMenu?: () => void; hover?: HoverHandlers; inRow?: boolean; className?: string; detail?: string; children?: ReactNode }) {
  const status = archivedShows(session) ? 'Archived' : STATUS_WORD[session.status];
  const said = named ? `${session.title}\n${session.account} (${HARNESS_WORD[session.harness]}) · ${status}` : `${session.account} · ${session.title} · ${status}`;
  const surfaceIcon = session.hostApp ? 'app' : SURFACE_ICON[session.surface];
  const canOpen = !session.hostApp || session.hostApp.openable;
  return (
    <Chip
      className={cx(named && 'ca-sesschip', className)}
      title={`${said}${detail ? `\n${detail}` : ''}`}
      does={onShow ? 'show it, right-click for its menu' : !canOpen ? undefined : session.hosted ? 'show it in the main window' : `open in ${sessionPlace(session, 'terminal')}`}
      act={onShow ?? (canOpen ? onOpen : undefined)}
      inRow={inRow}
      onMenu={onMenu}
      hover={hover}
    >
      {withStatus && <SessionGlyph s={session} size={10} />}
      {/* Named, the chip stands for the session: its emblem, where it has one, says which. */}
      {named && session.emblem ? <SessionEmblem emblem={session.emblem} of={session.key} size={14} /> : <Icon name={surfaceIcon} size={12} />}
      {named ? <span className="ca-sesschip-title">{session.title}</span> : <span>{session.account}</span>}
      {children}
    </Chip>
  );
}

/** A session's account where a line of text names it (its reply box's foot), as its chip shows it:
 *  the icon for where it runs and the name as typed, with its harness on hover. `small` sets it in
 *  a caption's size and color, for a line of captions. */
export function AccountLabel({ session, small = false }: { session: Session; small?: boolean }) {
  return (
    <span className={cx('ca-account', small && 'is-small')} title={`Its account: ${session.account} (${HARNESS_WORD[session.harness]})`}>
      <Icon name={session.hostApp ? 'app' : SURFACE_ICON[session.surface]} size={small ? 11 : 12} />
      <span className="ca-account-name">{session.account}</span>
    </span>
  );
}

/** A worktree as a chip, wherever a row names one: its project/repo for disposable worktrees, or
 *  its own name for reusable slots and panels that inspect a specific worktree (`alwaysName`),
 *  with `/ main` on two lines for main checkouts. When a project's org icon is shown, it replaces
 *  the generic folder icon. Another device's says which first, unless its row does (`withDevice`). */
export function WorktreeChip({ lane, short = false, note, alwaysName = false, withDevice = true, onShow, onMenu }: { lane: Lane; short?: boolean; note?: string | null; alwaysName?: boolean; withDevice?: boolean; onShow?: () => void; onMenu?: () => void }) {
  const branch = branchLabel(lane);
  const shown = useContext(ProjectShown);
  const avatar = useProjectAvatar(lane.project);
  const p = worktreeChipParts(lane, shown, { short, alwaysName });
  const icon = <Icon name={p.fallbackIcon} size={12} />;
  return (
    <Chip
      className="ca-wtchip"
      title={`${lane.device ? `On ${lane.device.name}: ` : ''}${lane.path}${branch ? `\nOn ${branch}` : ''}${note ? `\n${note}` : ''}`}
      does="show it in Worktrees, right-click for its menu"
      act={onShow}
      onMenu={onMenu}
    >
      {!avatar && icon}
      {withDevice && lane.device && (
        <span className="ca-wtchip-device">
          <i className={`ca-labeldot is-${lane.device.color}`} aria-hidden="true" />
          {deviceLabel(lane.device.name)}
        </span>
      )}
      {avatar && <ProjectIcon src={avatar} size={12} fallback={icon} />}
      <ProjectPrefix project={lane.project} beside={p.beside} withIcon={false} />
      {p.repoPrefix && <span className="ca-wtchip-more">{p.repoPrefix} /</span>}
      <span className="ca-wtchip-name">{p.name}</span>
      {p.mainSuffix && <span className="ca-wtchip-more">/ main</span>}
    </Chip>
  );
}

/** A PR's repo on its row, an outline chip as a place's is, named as GitHub names it, after its
 *  project where the window lists another or all of them. When a project's org icon is shown, it
 *  replaces the book icon. */
export function RepoChip({ repo, slug, project, onShowOnly }: { repo: string; slug: string; project?: string; onShowOnly?: () => void }) {
  const shown = useContext(ProjectShown);
  const avatar = useProjectAvatar(project);
  const p = repoChipParts(repo, project, shown);
  const icon = <Icon name="book" size={12} />;
  return (
    <Chip className="ca-repochip" title={slug} does={`show only ${repo}’s PRs`} act={onShowOnly} inRow>
      {avatar ? <ProjectIcon src={avatar} size={12} fallback={icon} /> : icon}
      <ProjectPrefix project={project} beside={[repo]} withIcon={false} />
      <span className="ca-repochip-name">{p.name}</span>
    </Chip>
  );
}

/** A PR's number, state and checks. With `onMenu`, a right-click on it shows the PR's own menu
 *  rather than the menu of the row it's on. With `onShow`, a click shows it in Codealong (its
 *  panel in PRs) and a double-click opens it on GitHub (`onOpen`), on a list's row too, where
 *  the click is then the chip's rather than the row's. With `onOpen` alone, a click opens it on
 *  GitHub, or with `inRow`, on a list's row, a double-click does. Without `titled`, it has no
 *  tooltip: a card shows instead (PrLink.tsx). Its review shows as a mark after its number
 *  (prStatus.ts `reviewMark`), but approved or changes asked for where it says in words where it
 *  stands, as the PR's header leads with it (`chipWord`: Ready to merge, Review requested…). An
 *  approval of an earlier commit is marked beside the words too, which say what GitHub says; the
 *  board's PR (`PrItem`) also says what's asked of you and of others. */
/** The board's PRs by URL, lowercased, where a window has them (MainBoardList.tsx): a chip drawn
 *  from a worktree's own record of its PR (`Lane.pr`, on its heading and its sessions' rows) says
 *  what only the board knows of it, how far a merged one has gone (`deploy`). */
export const BoardPrs = createContext<ReadonlyMap<string, PrItem>>(new Map());

export function PrChip({ pr: given, compact = false, titled = true, onMenu, onShow, onOpen, inRow = false }: { pr: Pr & Partial<Pick<PrItem, 'reviewRequested' | 'reviewersAsked' | 'requestedBy' | 'snoozedUntil' | 'autoReview' | 'base' | 'headOid' | 'deploy'>>; compact?: boolean; titled?: boolean; onMenu?: () => void; onShow?: () => void; onOpen?: () => void; inRow?: boolean }) {
  const board = useContext(BoardPrs);
  const deploy = given.deploy ?? board.get(given.url.toLowerCase())?.deploy;
  const pr = deploy ? { ...given, deploy } : given;
  const c = pr.checks;
  const open = pr.state !== 'merged' && pr.state !== 'closed';
  const deployed = pr.state === 'merged' && pr.deploy?.state === 'deployed';
  const word = chipWord(pr);
  const title = `#${pr.number} ${word}: ${pr.title}`;
  const twice = onShow && onOpen ? { run: onOpen, does: 'open it on GitHub' } : undefined;
  const found = reviewMark(pr);
  const mark = found && (compact || found.key === 'asked' || found.key === 'agent' || found.key === 'stale') ? found : null;
  return (
    <Chip kind="pr" className={`ca-pr--${chipShade(pr)}`} title={titled ? title : undefined} does={onShow ? 'show it in the main window' : 'open it on GitHub'} act={onShow ?? onOpen} twice={twice} inRow={inRow} onMenu={onMenu}>
      <Icon name={PR_ICON[pr.state]} size={12} stroke={1.75} />
      {/* One run of text, so the word sits on the number's baseline: as two pieces of the chip,
          each centered on its own, a zoomed page put the sans word a pixel below the mono. */}
      <span>
        #{pr.number}
        {!compact && <span className="ca-pr-word">{word}</span>}
      </span>
      {mark && (
        <span className={`ca-checks ca-prmark is-${mark.tone}`} title={mark.title}>
          <Icon name={mark.icon} size={11} stroke={2} />
        </span>
      )}
      {/* What keeps it from merging that no state says, as the PRs view's pill says it. */}
      {open && pr.merge === 'conflicts' && (
        <span className="ca-checks is-attn" title="Conflicts with its base: resolve them before it can merge">
          <Icon name="alert" size={11} stroke={2} />
        </span>
      )}
      {open && c.failed > 0 && (
        <span className="ca-checks is-fail" title={`${c.failed} failing`}>
          <Icon name="x" size={11} stroke={2.25} />
          {c.failed}
        </span>
      )}
      {open && c.failed === 0 && c.pending > 0 && (
        <span className="ca-checks is-pending" title={`${c.pending} running`}>
          <Icon name="circle-dashed" size={11} stroke={2} />
          {c.pending}
        </span>
      )}
      {open && c.failed === 0 && c.pending === 0 && c.passed > 0 && (
        <span className="ca-checks is-pass" title={`${c.passed} passed`}>
          <Icon name="check" size={11} stroke={2.25} />
          {c.passed}
        </span>
      )}
      {deployed && (
        <span className="ca-checks" title={prPills(pr)[0].title}>
          <Icon name="check" size={11} stroke={2.25} />
        </span>
      )}
    </Chip>
  );
}

/** How far a worktree has moved from the default branch on the remote, in words: `3 commits
 *  ahead of origin/main, 42 behind`. Null when it's even with it or git hasn't said. */
export function driftWords(g: GitInfo | null): string | null {
  const ahead = g?.baseAhead ?? 0;
  const behind = g?.baseBehind ?? 0;
  if (!g || (ahead === 0 && behind === 0)) return null;
  const base = g.base ?? 'the default branch';
  const commits = (n: number) => `${n.toLocaleString('en-US')} ${n === 1 ? 'commit' : 'commits'}`;
  if (behind === 0) return `${commits(ahead)} ahead of ${base}`;
  if (ahead === 0) return `${commits(behind)} behind ${base}`;
  return `${commits(ahead)} ahead of ${base}, ${behind.toLocaleString('en-US')} behind`;
}

/** Commits ahead of and behind the default branch on the remote: `↑3 ↓42`. Ahead is work the
 *  remote doesn't have yet, so it reads stronger than behind. */
export function Drift({ git: g }: { git: GitInfo | null }) {
  const words = driftWords(g);
  if (!g || !words) return null;
  const ahead = g.baseAhead ?? 0;
  const behind = g.baseBehind ?? 0;
  return (
    <span className="ca-drift" title={words}>
      {ahead > 0 && <span className="ca-drift-ahead">↑{ahead.toLocaleString('en-US')}</span>}
      {behind > 0 && <span className="ca-drift-behind">↓{behind.toLocaleString('en-US')}</span>}
    </span>
  );
}

export function BranchLabel({ branch, ahead, behind, dirty }: { branch: string; ahead?: number; behind?: number; dirty?: number }) {
  return (
    <span className="ca-branch" title={branch}>
      <Icon name="branch" size={12} />
      <span className="ca-branch-name">{middleTruncate(branch, 34)}</span>
      {ahead || behind ? (
        <span className="ca-branch-ab">
          {ahead ? `↑${ahead}` : ''}
          {ahead && behind ? ' ' : ''}
          {behind ? `↓${behind}` : ''}
        </span>
      ) : null}
      {dirty ? (
        <span className="ca-branch-dirty" title={`${dirty} uncommitted`}>
          ● {dirty}
        </span>
      ) : null}
    </span>
  );
}
