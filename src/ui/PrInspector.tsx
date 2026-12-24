// A PR in the right sidebar: a short header first, as a session's is (SessionHeader.tsx): its
// number and title with what merges it (MergeBox.tsx) and the panel's buttons, one line of where
// it comes from, the worktree that holds it too, one lane of where it stands on GitHub (its pills,
// the checks that fail, its size and its labels, PrLabels.tsx, and what holds back its merge), and
// the sessions that worked on it, on this Mac and your others, a line
// each (PanelSession.tsx `PanelSessions`). Its details, open for every PR once you open them, add
// the whole title, its times and commits, under the header. Then its
// parts as tabs, one shown at a time, by whose words they are: Description (the author's, as
// GitHub renders it), Changes (its changed files with their diffs, PrFiles.tsx, which the file
// count in the header and ⌥⌘F go to) and Reviews (yours first: the agent's, your draft on GitHub,
// AgentReview.tsx; then everyone's, each person's verdict with what they wrote, PrReviewers.tsx).
// In PRs the panel can take the whole window (⇧⌘F, App.tsx). The tabs stay at the top as what's
// under them scrolls. A PR opens on the tab it showed last, else on its description, whatever
// waits on its Reviews tab (asked 2026-12-16: that tab's count and the line over the box say
// what's there); a window keeps which (`usePrTab`), so the line over its box can show the Reviews
// tab. `PrDetails` is that body on its own, which the panel and a PR's card
// (PrCard.tsx) each scroll under the strip of what's commonly done to the PR (PrStrip.tsx:
// Approve, Comment, Snooze, Review with, GitHub) and over the box that reviews it (PrBox.tsx),
// fixed at their foot; the card's strip works through what waits on you too. GitHub not
// answering fails its reads together (its details, the merge box's, your review's), so that's
// said once, in a card over the box (PrBox.tsx `Unanswered`), as a session's failures are over
// its reply box; what didn't come says only that it's not read.
//
// The description is GitHub's own rendering (`bodyHTML`), which GitHub sanitizes; the page's
// content security policy blocks scripts on top of that. Links in it open in the browser, but
// for one to a PR the board lists, which shows here.

import { useEffect, useId, useLayoutEffect, useRef, useState, useSyncExternalStore, type MouseEvent as ReactMouseEvent } from 'react';
import type { PrTab } from '../agentReview';
import { below, showContextMenu } from '../contextMenu';
import { openPrFile, openUrl, prCommentAsks, prDetail } from '../api';
import { useEditorIcons } from '../editors';
import { absolute, ago, count } from '../format';
import { prFileMenu } from '../menus';
import { fileOnGitHub, firstChanged, parsePatch } from '../prFiles';
import { asksFor, commentsToAsk, primaryWords, reviewedBefore } from '../prStatus';
import { openFromOthers, reviewersOf, reviewsCount } from '../prReviews';
import { useYourReview } from '../prDraft';
import { sinceNote } from '../review';
import { readSinceAgain, showSince, useSince, useSinceShown } from '../since';
import type { Report } from '../report';
import type { Board, Lane, PrDetail, PrFile, PrItem, ReviewsCfg, Session, TeamFile, Usage } from '../types';
import { PrReview } from './AgentReview';
import { PrBoxView, usePrBox } from './PrBox';
import { MergeBox, type MergeGoesOn } from './MergeBox';
import { LaneName } from './LaneName';
import { PanelSessions, type ShowSession } from './PanelSession';
import { PrFiles, type FileOpener, type FilesFinder } from './PrFiles';
import { PrLabels } from './PrLabels';
import { PrPills } from './PrPills';
import { PrReviewers } from './PrReviewers';
import { prActions, PrStrip } from './PrStrip';
import { BranchLabel, Button, cx, headerMenu, Icon, Tabs, type PanelBackTo } from './primitives';
import { ProjectPrefix, ProjectSaidHere } from './ProjectSaid';
import { PrGlyph, prIsOpen, reviewSnoozed, snoozedFrom, syncWords, type PrPlace, type PrRowItem } from './PrsView';
import type { Queue } from './SessionPanel';
import { Tip } from './Tip';
import { untilWords } from '../snooze';
import { errorText, githubDidntAnswer } from '../report';
import { flag, useStored } from '../stored';
import { onReload, reloadCount, useReloads } from '../reload';
import { clearNotice, failedNotice, reportNotice } from '../notices';
import { cmd, keysIn, keysSaid } from '../platform';
import { prRefOf } from '../prLinks';
import { followPrLink } from './PrLink';

/** Whether a PR's details are open, for every PR, as you left them. */
const DETAILS_KEY = 'codealong.prDetailsOpen';

/** Details already fetched, by PR and last update, so going back to a PR is instant; a reload
 *  reads them again. */
const cache = new Map<string, PrDetail>();
onReload(() => cache.clear());

/** Jev's word on comments already asked about, by comment id, across PRs. */
const askCache = new Map<string, Record<string, number>>();

/** The tab each PR showed last, kept while the window goes from one PR to the next, and the
 *  panels that show it, which hear when it changes. */
const tabsShown = new Map<string, PrTab>();
const tabWatchers = new Set<() => void>();

function watchTabs(cb: () => void): () => void {
  tabWatchers.add(cb);
  return () => void tabWatchers.delete(cb);
}

/** Has a PR's panel show `tab`, open already or when it opens: a pick in its tab bar, or a link
 *  to its files or to what was written on it (PrLink.tsx). */
export function showPrTab(key: string, tab: PrTab) {
  tabsShown.set(key, tab);
  for (const cb of tabWatchers) cb();
}

/** Which of a PR's tabs shows, for its details and what's beside them: the one it showed last,
 *  else Description. `show` brings a tab into view from outside the tab bar (the line over the
 *  box), `shown` counting those. */
export interface PrTabs {
  tab: PrTab;
  pick: (to: PrTab) => void;
  show: (to: PrTab) => void;
  shown: number;
}

export function usePrTab(pr: PrItem): PrTabs {
  const kept = useSyncExternalStore(watchTabs, () => tabsShown.get(pr.key));
  const [shown, setShown] = useState(0);
  const tab = kept ?? 'description';
  const pick = (to: PrTab) => showPrTab(pr.key, to);
  return { tab, pick, show: (to) => (pick(to), setShown((n) => n + 1)), shown };
}

/** What the worktree says of itself: how it stands against GitHub when it holds the PR, otherwise
 *  what it has moved on to, when that's known. */
function placeNote({ lane, holds }: PrPlace, prNumber: number, head: string): string | null {
  if (holds) return syncWords(lane.git);
  if (lane.pr && lane.pr.number !== prNumber) return `now on #${lane.pr.number}`;
  if (lane.branch && lane.branch !== head) return `now on ${lane.branch}`;
  return null;
}

/** What the details need: the PR with where it lives, and what a click on a worktree or session
 *  there does. */
export interface PrDetailsProps {
  item: PrRowItem;
  /** The board doesn't list it (NamedPr.tsx). What the engine does by the board's own record of a
   *  PR isn't offered then: Ask, a file in your editor, and Codealong's reviews. */
  unlisted?: boolean;
  now: number;
  /** The PR's menu, as its row has it: from the ⋯ button on the title's line, below it, and at
   *  the pointer from a right-click on the header (a PR's card, PrCard.tsx, takes one anywhere
   *  on it too). */
  onMenu?: (at?: { x: number; y: number }) => void;
  /** A click on a session: the main window's panel shows it in Sessions, a PR's card in the
   *  session's place (PrCard.tsx). In the main window a hover shows it in the peek
   *  (PanelSession.tsx `PeekOnHover`). */
  onShowSession: ShowSession;
  /** Opens a session where it runs. */
  onOpenSession: (lane: Lane, session: Session) => void;
  onShowLane: (lane: Lane) => void;
  /** Right-click on a worktree. */
  onLaneMenu: (lane: Lane) => void;
  /** Right-click on a session. */
  onSessionMenu: (lane: Lane, session: Session) => void;
  /** ⌥⌘F goes to the files' filter (PrFiles.tsx). */
  keys?: boolean;
  /** A window that goes on to the next PR as one is merged (MergeBox.tsx). */
  goesOn?: MergeGoesOn;
  /** Which tab shows (`usePrTab`). */
  tabs: PrTabs;
  /** In PRs: whether the panel takes the whole window, and the way to switch. */
  maximized?: boolean;
  onMaximize?: () => void;
  /** How a window says something it did didn't work: with it, a changed file opens on GitHub,
   *  and with the board's `apps` too, in your editors (`fileOpener`). */
  report?: Report;
  apps?: Board['apps'];
  /** The repos' team files, for the Reviews tab (AgentReview.tsx). */
  teamFiles?: TeamFile[];
  /** The head over the panel names it, with its menu (PanelHead.tsx, `PrName`): the header starts
   *  with where it comes from, and its tools beside that. */
  named?: boolean;
  /** Told whether GitHub didn't answer its reads, which the box says (PrBox.tsx `Unanswered`). */
  onUnanswered?: (unanswered: boolean) => void;
}

/** How the PR's changed files open outside the window: as a diff in the editor that opens one,
 *  at a line in yours where a worktree here holds the PR, and on GitHub. */
function fileOpener(item: PrRowItem, allApps: Board['apps'] | undefined, icons: ReturnType<typeof useEditorIcons>, report: Report, since: string | null, unlisted: boolean): FileOpener {
  const { pr } = item;
  const apps = unlisted ? undefined : allApps;
  const holds = item.places.find((p) => p.holds);
  const diff = apps?.diffEditor ?? null;
  const yours = holds && apps ? { id: apps.editorId, name: apps.editor } : null;
  const failed = (e: unknown) => report.error(errorText(e));
  const open = (f: PrFile, how: 'diff' | 'file', line?: number | null) => {
    if (how === 'diff' && diff) report.info(`Opening the diff of ${f.path.split('/').pop()} in ${diff.name}…`);
    openPrFile({ pr: pr.key, path: f.path, previous: f.previous, status: f.status, how, line, since }).catch(failed);
  };
  const github = (f: PrFile) => void fileOnGitHub(pr.url, f.path).then(openUrl).catch(failed);
  return {
    diff: diff && { name: diff.name, icon: icons[diff.id]?.url },
    file: yours && { name: yours.name, icon: icons[yours.id]?.url },
    before: since ? `${since.slice(0, 7)}, which you last reviewed` : 'where its branch began',
    after: holds ? `your copy in ${holds.lane.callsign}` : 'the PR’s',
    open,
    github,
    menu: (f) => {
      const line = f.patch ? firstChanged(parsePatch(f.patch)) : null;
      const spec = prFileMenu(f.path, {
        report,
        diff: diff ? { editor: diff.name, icon: icons[diff.id]?.menu, run: () => open(f, 'diff') } : undefined,
        file: yours ? { editor: yours.name, icon: icons[yours.id]?.menu, line, run: () => open(f, 'file', line) } : undefined,
        github: () => github(f),
      });
      void showContextMenu(spec).catch(failed);
    },
  };
}

interface PrInspectorProps extends Omit<PrDetailsProps, 'tabs'> {
  /** How the box says a verdict went. */
  report: Report;
  /** Shown in place of another panel (a session's, a worktree's, a todo's), from its PR chip:
   *  the way back to it, at the start of its head. */
  back?: PanelBackTo;
  /** Its view's way through what waits on you (PRs': the PRs waiting on your review), on its
   *  head with Next (⌘]); what's left, or why Next does nothing, where it's another view's. */
  queue?: Queue;
  nowhere?: string;
  /** The board's worktrees and plan usage, for where a review starts and on which account. */
  lanes: Lane[];
  usage: Usage[];
  /** The board's `[reviews]` for the PR's repo, for whom Review with… starts on by default. */
  reviews?: ReviewsCfg | null;
}

export function PrInspector({ report, lanes, usage, reviews, back, queue, nowhere, ...details }: PrInspectorProps) {
  const { pr } = details.item;
  const tabs = usePrTab(pr);
  const [unanswered, setUnanswered] = useState(false);
  const box = usePrBox(pr, { report, usage, now: details.now, unlisted: details.unlisted });
  const actions = prActions(pr, box, { report, lanes, usage, reviews, now: details.now });
  return (
    <aside className="ca-insp ca-prpanel" aria-label={`#${pr.number} details`} data-find="files">
      <PrStrip pr={pr} actions={actions} box={box} hotkeys={{ nowhere }} queue={queue} back={back} head={{ mark: <PrGlyph pr={pr} />, name: <PrName pr={pr} />, onMenu: details.onMenu, menuTitle: MENU_HAS }} />
      <div className="ca-prinsp ca-prpanel-body">
        <PrDetails {...details} named keys report={report} tabs={tabs} onUnanswered={setUnanswered} />
      </div>
      <PrBoxView pr={pr} box={box} keys={{ approve: keysSaid('⌘⏎'), comment: keysSaid('⌥⌘⏎') }} ownKeys onShow={tabs.show} tab={tabs.tab} unanswered={unanswered} />
    </aside>
  );
}

/** What a PR's ⋯ says it has. */
const MENU_HAS = 'Review with, approve, snooze, pin, copy and more';

/** A PR by its number and title, after its state (`PrGlyph`): at the start of its header, or of the head over its panel in
 *  the main window (PanelHead.tsx). `whole` shows all of a title too long for its room. */
function PrName({ pr, whole = false }: { pr: PrItem; whole?: boolean }) {
  return (
    <>
      <span className="ca-insp-call">#{pr.number}</span>
      <h3 className="ca-prinsp-title" title={whole ? undefined : pr.title}>
        {pr.title}
      </h3>
    </>
  );
}

/** What a tab shows in place of the PR's details while it hasn't them: why they couldn't be read,
 *  but for GitHub not answering, which the details say once over the tabs, or that they're being
 *  read (`reading`). */
function Unread({ error, reading }: { error: string | undefined; reading: string }) {
  if (githubDidntAnswer(error)) return <p className="ca-empty">Not read.</p>;
  return error ? <p className="ca-form-error">{error}</p> : <p className="ca-empty">{reading}</p>;
}

/** The PR itself: its header with the merge box and where it lives on this Mac, its details when
 *  they're open, then its tabs: its description, its files, your review and everyone's. */
export function PrDetails({ item, unlisted = false, now, onMenu, onShowSession, onOpenSession, onShowLane, onLaneMenu, onSessionMenu, keys, goesOn, tabs, maximized, onMaximize, report, apps, teamFiles, named, onUnanswered }: PrDetailsProps) {
  const { pr } = item;
  // Its details, open or not as you left them for every PR.
  const [open, setOpen] = useStored(DETAILS_KEY, flag, false);
  const icons = useEditorIcons(apps);
  const files = useRef<FilesFinder>(null);
  const idBase = `prtab${useId()}`;

  const { tab } = tabs;
  const bar = useRef<HTMLDivElement>(null);
  const panels = useRef<Record<PrTab, HTMLDivElement | null>>({ description: null, changes: null, review: null });
  // A tab picked while the tabs are stuck at the top shows from its start, under them.
  const fromTop = useRef(false);
  const pick = (to: PrTab) => {
    const at = bar.current?.getBoundingClientRect();
    const view = bar.current?.parentElement?.getBoundingClientRect();
    fromTop.current = !!at && !!view && at.top - view.top < 2 && (bar.current?.parentElement?.scrollTop ?? 0) > 0;
    tabs.pick(to);
  };
  useLayoutEffect(() => {
    if (!fromTop.current) return;
    fromTop.current = false;
    panels.current[tab]?.scrollIntoView({ block: 'start' });
  }, [tab]);
  // A tab shown from outside the bar (the line over the box) comes into view from its start.
  useLayoutEffect(() => {
    if (tabs.shown > 0) panels.current[tab]?.scrollIntoView({ block: 'start' });
    // eslint-disable-next-line react-hooks/exhaustive-deps -- tabs.shown counts external show requests; including tab would scroll on ordinary tab switches
  }, [tabs.shown]);
  // Your review on GitHub, read while its tab shows, and for a draft the agent made.
  const yours = useYourReview(pr, tab === 'review' || pr.autoReview?.stage === 'drafted');
  const draft = yours?.review?.draft;
  const cacheKey = `${pr.key}@${pr.updatedAt}`;
  const [state, setState] = useState<{ key: string; detail?: PrDetail; error?: string }>({ key: '' });
  const reloads = useReloads();

  useEffect(() => {
    const hit = cache.get(cacheKey);
    if (hit) {
      setState({ key: cacheKey, detail: hit });
      return;
    }
    let live = true;
    // Read again for a reload, what was read stays up meanwhile, and after a read that fails.
    const kept = (was: { key: string; detail?: PrDetail }) => (was.key === cacheKey ? was.detail : undefined);
    setState((was) => ({ key: cacheKey, detail: kept(was) }));
    prDetail(pr.repoSlug, pr.number)
      .then((d) => {
        // Not one asked before a reload, which would put back what the reload forgot.
        if (reloadCount() === reloads) cache.set(cacheKey, d);
        if (live) setState({ key: cacheKey, detail: d });
      })
      .catch((e: unknown) => {
        if (live) setState((was) => ({ key: cacheKey, detail: kept(was), error: errorText(e) }));
      });
    return () => {
      live = false;
    };
  }, [cacheKey, pr.repoSlug, pr.number, reloads]);

  const detail = state.key === cacheKey ? state.detail : undefined;

  // What changed since your last review, where the PR has moved on from its commit: Changes
  // shows it in place of every change while you have it do so.
  const reviewed = reviewedBefore(pr);
  const sinceOn = useSinceShown(pr.key);
  const since = useSince(pr.repoSlug, reviewed, reviewed ? (pr.headOid ?? null) : null);
  const changedSince = reviewed && sinceOn && since?.since?.follows ? since.since : null;
  // Its files open in your editor beside where its branch began, or, showing what changed since
  // your review, beside the commit you reviewed, which the files' own words are of.
  const opener = report && fileOpener(item, apps, icons, report, changedSince ? reviewed : null, unlisted);
  const sinceScope = reviewed
    ? {
        commit: reviewed,
        on: sinceOn,
        onPick: (on: boolean) => showSince(pr.key, on),
        title: `Only what changed since your review of ${reviewed.slice(0, 7)}${since?.since?.follows ? `: ${count(since.since.commits, 'commit')}` : ''}`,
        note: since?.error ? (
          <>
            Couldn’t read what changed since {reviewed.slice(0, 7)}: {since.error}{' '}
            <button type="button" className="ca-linkbtn" onClick={() => pr.headOid && readSinceAgain(pr.repoSlug, reviewed, pr.headOid)}>
              Try again
            </button>
          </>
        ) : (
          sinceNote(reviewed, since?.since ?? null)
        ),
      }
    : undefined;

  // Once the comments are showing, Jev says which ask for a change (when that's on); the markers
  // arrive after, so the panel never waits on it.
  const [asks, setAsks] = useState<{ key: string; asks: Record<string, number> }>({ key: '', asks: {} });
  useEffect(() => {
    if (!detail?.comments) return;
    const hit = askCache.get(cacheKey);
    if (hit) {
      setAsks({ key: cacheKey, asks: hit });
      return;
    }
    let live = true;
    const ask = commentsToAsk(detail.comments).map((c) => ({ id: c.id, author: c.author, body: c.body, path: c.path }));
    prCommentAsks(pr.title, pr.project, ask)
      .then((a) => {
        askCache.set(cacheKey, a);
        clearNotice('jev-pr-comments');
        if (live) setAsks({ key: cacheKey, asks: a });
      })
      .catch((e: unknown) => reportNotice(failedNotice('jev-pr-comments', 'Can’t read PR comments', `Couldn’t say which comments on “${pr.title}” ask for something`, e)));
    return () => {
      live = false;
    };
  }, [detail, cacheKey, pr.title, pr.project]);
  const comments = detail?.comments ?? [];
  const asking = asksFor(comments, asks.key === cacheKey ? asks.asks : {});
  // Everyone on it, each with what they wrote, once it's read.
  const reviewers = detail ? reviewersOf(detail, pr.author, asking) : null;
  const stillOpen = reviewers ? openFromOthers(reviewers) : 0;
  const counted = reviewsCount(draft, stillOpen);
  const error = state.key === cacheKey ? state.error : undefined;
  // GitHub not answering fails its reads together (the details, the merge box's, your review's):
  // that's said once, over the box, and nowhere else (`Unread`).
  const [boxError, setBoxError] = useState<string>();
  // Where in the header's lane the merge box says where the PR stands.
  const [standingIn, setStandingIn] = useState<HTMLElement | null>(null);
  const unanswered = [error, yours?.error, boxError].some(githubDidntAnswer);
  useEffect(() => onUnanswered?.(unanswered), [onUnanswered, unanswered]);
  const requested = pr.reviewRequested && prIsOpen(pr);

  // Where it lives: the worktree that holds it on the line of where it comes from, and the sessions
  // on it, wherever they are, under the header.
  const places = item.places.map((p) => ({ lane: p.lane, sessions: p.sessions, note: placeNote(p, pr.number, pr.head) }));
  const home = places[item.places.findIndex((p) => p.holds)];

  // Links in the description open in the browser rather than inside the app, but for a link to a
  // PR, which shows here as one in a conversation does (PrLink.tsx `followPrLink`).
  const onBodyClick = (e: ReactMouseEvent<HTMLDivElement>) => {
    const a = (e.target as Element).closest('a');
    if (!a) return;
    e.preventDefault();
    const href = a.getAttribute('href') ?? '';
    const linked = prRefOf(href);
    if (linked) followPrLink(href, linked, cmd(e));
    else if (/^https?:\/\//.test(href)) void openUrl(href);
  };

  // What merges it, before the panel's buttons, as a session's Open button is before its own: at the
  // end of the title's line, or of the first one under a head that has the title.
  const merge = <MergeBox key={pr.key} pr={pr} goesOn={goesOn} report={report} onFailed={setBoxError} standingIn={standingIn} />;
  const tools = (
    <div className="ca-prinsp-tools">
      {named && merge}
      {onMaximize && (
        <Button
          variant="ghost"
          size="sm"
          icon={maximized ? 'minimize' : 'maximize'}
          aria-label={maximized ? 'Show the list' : 'Expand to the window'}
          aria-pressed={maximized}
          title={keysIn(maximized ? 'Show the list again (⇧⌘F)' : 'Expand to the whole window (⇧⌘F)')}
          onClick={onMaximize}
        />
      )}
      <Button
        variant="ghost"
        size="sm"
        icon={open ? 'chevron-up' : 'chevron-down'}
        aria-label="Details"
        aria-expanded={open}
        title={open ? 'Fewer details' : 'More details: its whole title, when it was opened and its commits'}
        className={cx('ca-detailsbtn', open && 'is-on')}
        onClick={() => setOpen(!open)}
      />
      {onMenu && !named && <Button variant="ghost" size="sm" icon="dots" aria-label="More" aria-haspopup="menu" title={MENU_HAS} onClick={(e) => onMenu(below(e.currentTarget))} />}
    </div>
  );

  return (
    <>
      <header className={cx('ca-prinsp-head', open && 'is-open', named && 'is-named')} onContextMenu={headerMenu(onMenu && (() => onMenu()))}>
        {named ? (
          tools
        ) : (
          <div className="ca-prinsp-top">
            <PrGlyph pr={pr} />
            <PrName pr={pr} whole={open} />
            {merge}
            {tools}
          </div>
        )}
        <div className="ca-prinsp-meta">
          <ProjectPrefix project={pr.project} beside={[pr.repo]} />
          <span title={pr.repoSlug}>{pr.repo}</span>
          <span aria-hidden="true">·</span>
          {home && (
            <>
              <ProjectSaidHere project={pr.project}>
                <LaneName lane={home.lane} withDevice note={home.note} onShow={() => onShowLane(home.lane)} onMenu={() => onLaneMenu(home.lane)} />
              </ProjectSaidHere>
              <span aria-hidden="true">·</span>
            </>
          )}
          <BranchLabel branch={pr.head} />
          {pr.base && (
            <>
              <span aria-hidden="true">→</span>
              <span className="ca-prinsp-base" title={`Into ${pr.base}`}>
                {pr.base}
              </span>
            </>
          )}
          <span aria-hidden="true">·</span>
          <span>by {pr.mine ? 'you' : (pr.author ?? 'unknown')}</span>
          <span aria-hidden="true">·</span>
          <span title={`Opened ${absolute(pr.createdAt)}, updated ${absolute(pr.updatedAt)}`}>updated {ago(pr.updatedAt, now)} ago</span>
        </div>
        <div className="ca-prinsp-status">
          {reviewSnoozed(pr) ? (
            <span className="ca-tag" title={`Out of ${snoozedFrom(pr)} and off the floating bar until then`}>
              <Icon name="moon" size={12} />
              {pr.reviewRequested ? 'Review snoozed' : 'Snoozed'} until {untilWords(pr.snoozedUntil, now)}
            </span>
          ) : (
            requested && <span className="ca-tag is-attn">Your review requested</span>
          )}
          <PrPills pr={pr} />
          {/* Which checks fail, after the pill that says how many. */}
          {pr.checks.failing.length > 0 && (
            <span className="ca-prcard-failing">
              {pr.checks.failing.slice(0, 8).map((name) => (
                <code key={name} className="ca-ic">
                  {name}
                </code>
              ))}
            </span>
          )}
          {/* The pills say a failing check over the ones still running: these say they run. */}
          {pr.checks.pending > 0 && pr.checks.failed > 0 && <span className="ca-meta">{pr.checks.pending} running</span>}
          <span className="ca-meta ca-prinsp-size">
            +{pr.additions.toLocaleString('en-US')} −{pr.deletions.toLocaleString('en-US')} in{' '}
            {detail ? (
              <button type="button" className="ca-linkbtn ca-prinsp-files" title="Go to the files, under Changes" onClick={() => files.current?.find()}>
                {pr.changedFiles} {pr.changedFiles === 1 ? 'file' : 'files'}
              </button>
            ) : (
              `${pr.changedFiles} ${pr.changedFiles === 1 ? 'file' : 'files'}`
            )}
          </span>
          <PrLabels labels={pr.labels} />
          <span ref={setStandingIn} className="ca-prinsp-standing" />
        </div>
        <PanelSessions
          key={pr.key}
          places={places}
          label="Its sessions"
          project={pr.project}
          now={now}
          home={home?.lane.id}
          primary={item.primary && { key: item.primary.key, means: primaryWords(item.primary) }}
          onShowLane={onShowLane}
          onLaneMenu={onLaneMenu}
          onShowSession={onShowSession}
          onOpenSession={onOpenSession}
          onSessionMenu={onSessionMenu}
        />
      </header>

      {open && (
        <dl className="ca-kv ca-prinsp-kv">
          <dt>Repo</dt>
          <dd>{pr.repoSlug}</dd>
          <dt>Branch</dt>
          <dd className="ca-code">
            {pr.head}
            {pr.base ? ` → ${pr.base}` : ''}
          </dd>
          <dt>Author</dt>
          <dd>{pr.mine ? 'you' : (pr.author ?? 'unknown')}</dd>
          <dt>Opened</dt>
          <dd title={absolute(pr.createdAt)}>{ago(pr.createdAt, now)} ago</dd>
          <dt>Updated</dt>
          <dd title={absolute(pr.updatedAt)}>{ago(pr.updatedAt, now)} ago</dd>
          {detail && (
            <>
              <dt>Commits</dt>
              <dd>{detail.commits}</dd>
            </>
          )}
        </dl>
      )}

      <div ref={bar} className="ca-prtabs">
        <Tabs
          label={`#${pr.number}`}
          idBase={idBase}
          value={tab}
          onPick={pick}
          tabs={[
            { id: 'description', label: 'Description', title: 'What its author says it does' },
            { id: 'changes', label: 'Changes', count: pr.changedFiles, title: keysIn('The files it changes, with their diffs (⌥⌘F filters them)') },
            {
              id: 'review',
              label: 'Reviews',
              count: counted.count,
              busy: pr.autoReview?.stage === 'reviewing',
              title: pr.autoReview?.stage === 'reviewing' && !draft ? 'An agent is reviewing it' : counted.title,
            },
          ]}
        />
      </div>

      <div ref={(el) => void (panels.current.description = el)} className="ca-prtab-panel" role="tabpanel" id={`${idBase}-description`} aria-labelledby={`${idBase}-description-tab`} hidden={tab !== 'description'}>
        <section className="ca-insp-sec" aria-label="Description">
          {detail && error && !githubDidntAnswer(error) && <p className="ca-form-error">{error}</p>}
          {!detail && <Unread error={error} reading="Loading…" />}
          {!detail && !error && <Tip place="pr" className="ca-prinsp-tip" />}
          {detail &&
            (detail.bodyHtml.trim() ? (
              <div className="ca-prbody" onClick={onBodyClick} dangerouslySetInnerHTML={{ __html: detail.bodyHtml }} />
            ) : (
              <p className="ca-empty">No description.</p>
            ))}
        </section>
      </div>

      <div ref={(el) => void (panels.current.changes = el)} className="ca-prtab-panel" role="tabpanel" id={`${idBase}-changes`} aria-labelledby={`${idBase}-changes-tab`} hidden={tab !== 'changes'}>
        {detail ? (
          <PrFiles
            key={pr.key}
            ref={files}
            prKey={pr.key}
            files={changedSince ? changedSince.files : detail.files}
            total={changedSince ? changedSince.files.length : pr.changedFiles}
            more={changedSince ? changedSince.moreFiles : detail.moreFiles}
            keys={keys}
            onShow={() => pick('changes')}
            opener={opener}
            since={sinceScope}
          />
        ) : (
          <section className="ca-insp-sec">
            <Unread error={error} reading="Loading…" />
          </section>
        )}
      </div>

      <div ref={(el) => void (panels.current.review = el)} className="ca-prtab-panel" role="tabpanel" id={`${idBase}-review`} aria-labelledby={`${idBase}-review-tab`} hidden={tab !== 'review'}>
        <PrReview pr={pr} detail={detail} now={now} yours={yours} sessions={item.sessions} onShowSession={onShowSession} teamFiles={teamFiles} others={reviewers && reviewers.length > 0} />
        {detail && reviewers ? (
          <PrReviewers reviewers={reviewers} detail={detail} asks={asking} open={stillOpen} now={now} />
        ) : (
          <section className="ca-insp-sec">
            <Unread error={error} reading="Reading its reviews…" />
          </section>
        )}
      </div>
    </>
  );
}
