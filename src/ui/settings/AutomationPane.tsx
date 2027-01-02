// Automation pane (limits, session recovery, automatic PR reviews, own-PR reviews, and nudges).

import { useEffect, useMemo, useState } from 'react';
import { openTeamFile, startOptions, takeTeamSettings } from '../../api';
import { HARNESS_WORD, MOVES_ACCOUNTS } from '../../harness';
import { nudgeKind, nudgeMerges, withMerges } from '../../prStatus';
import { ASKING_SCOPE, type Field, mineOf, offerWords, pullRequestsFor, PULL_REQUESTS_OFF, repoChoices, reviewsEverywhere, reviewsFor, type Reviews, sourceOf, type Source, teamFileOf, withOwn, withPullRequests, withRepo, withReviews, without } from '../../repoSettings';
import { groupReviewWords, reviewsRunIn } from '../../review';
import { errorText } from '../../report';
import { withLists } from '../../start';
import type { AgentMove, AutoPick, Lane, LimitsCfg, NudgeAbout, OwnReviewsCfg, Profile, PullRequestsCfg, RepoCfg, ReviewPost, ReviewsCfg, ReviewStart, ReviewSubmit, RoutingGroup, SessionsCfg, StartAccount, StartOptions, TeamCfg, TeamFile, Usage, Verdict } from '../../types';
import { AgentPromptBox } from '../AgentPromptBox';
import { Button, CheckBox, cx, Icon, Seg } from '../primitives';
import { ProfileSelect } from '../ProfileSelect';
import { KeepConversationsField } from './KeepConversations';
import { AGENT_MOVE, hibernateOptions, keepDoneWorktreesOptions, WHEN_BOT_SIGNED_OUT, WHEN_LIMITED, type PaneProps } from './shared';

/** `[limits] when_hit` and `continue_when_lifted`: what's done about a session its account's
 *  usage limit stopped; `use_expiring_resets`, about a limit reset that's about to be lost; `[sessions] continue_after_network_error`, about one a lost connection
 *  stopped; `continue_after_sign_in`, about one its account's sign-in stopped, and
 *  `when_bot_signed_out`, about a bot's;
 *  `[sessions] continue_after_restart`, about one Codealong runs that its quitting cut
 *  off; `[sessions] resume_for_any_session` and `resume_for_sessions_it_started`, about one
 *  that stopped before another session sent it a message; `resume_for_pr_news`, about a PR's
 *  primary session that stopped before its PR had news for it; and `hibernate_after`, about one
 *  left idle a long while. */
export function LimitsField({ cfg, disabled, onSave }: PaneProps) {
  // Older preview config.json snapshots may omit `limits` or `sessions` (or individual keys).
  const rawLimits: Partial<LimitsCfg> | undefined = cfg.limits;
  const limits: LimitsCfg = { when_hit: 'suggest', continue_when_lifted: true, use_expiring_resets: true, ...rawLimits };
  const value = limits.when_hit;
  const lifted = limits.continue_when_lifted ?? true;
  const agents = MOVES_ACCOUNTS.map((h) => HARNESS_WORD[h]).join(', ');
  const rawSessions: Partial<SessionsCfg> | undefined = cfg.sessions;
  const sessions: SessionsCfg = {
    block_flagged_sessions: true,
    continue_after_network_error: true,
    continue_after_sign_in: true,
    continue_after_restart: true,
    resume_for_sessions_it_started: true,
    resume_for_any_session: true,
    resume_for_pr_news: true,
    live_replies: false,
    hibernate_after: 0,
    keep_done_worktrees: 3,
    keep_conversations: 0,
    show_started: false,
    agent_move: 'ask',
    when_bot_signed_out: 'move',
    ...rawSessions,
  };
  const continues = sessions.continue_after_network_error;
  const signsIn = sessions.continue_after_sign_in ?? true;
  const restarts = sessions.continue_after_restart ?? true;
  const resumes = sessions.resume_for_sessions_it_started ?? true;
  const resumesAny = sessions.resume_for_any_session ?? true;
  const resumesForPrs = sessions.resume_for_pr_news ?? true;
  const hibernateAfter = sessions.hibernate_after ?? 0;
  const keepDone = sessions.keep_done_worktrees ?? 3;
  const agentMove: AgentMove = sessions.agent_move ?? 'ask';
  const botSignedOut = sessions.when_bot_signed_out ?? 'move';
  const saveSessions = (change: Partial<SessionsCfg>) => void onSave({ ...cfg, sessions: { ...sessions, ...change } });
  return (
    <fieldset className="ca-settings-fields" disabled={disabled}>
      <label className="ca-field ca-settings-check">
        <CheckBox checked={sessions.block_flagged_sessions ?? true} onChange={(on) => saveSessions({ block_flagged_sessions: on })} />
        <span>Block automations for flagged sessions</span>
        <small>When a provider’s safety filter ends a session’s turn, keep that session out of automatic messages, resumes and account moves. One whose agent got past a blocked reply by itself isn’t flagged. The flag stays across later turns. You can still reply yourself. If it was reviewing a pull request, that pull request’s automatic reviews go to another provider’s account from then on, in a new session, or pause where the reviewer you picked has none; other pull requests aren’t affected. If it’s a pull request’s primary session, that pull request’s reviews and follow-ups pause.</small>
      </label>
      <div className="ca-field">
        <span>When a session hits its usage limit</span>
        <Seg className="ca-settings-theme" label="When a session hits its usage limit" options={WHEN_LIMITED} value={value} onPick={(id) => id !== value && void onSave({ ...cfg, limits: { ...limits, when_hit: id } })} />
        <small>
          {WHEN_LIMITED.find((w) => w.id === value)?.says} It goes to another account of its agent ({agents}) that has room by its meters and by what its own sessions last heard. The first reply there reads the whole conversation again, since a prompt cache is an account’s own.
        </small>
      </div>
      <div className="ca-field">
        <span>When a bot’s account is signed out</span>
        <Seg className="ca-settings-theme" label="When a bot’s account is signed out" options={WHEN_BOT_SIGNED_OUT} value={botSignedOut} onPick={(id) => id !== botSignedOut && saveSessions({ when_bot_signed_out: id })} />
        <small>
          {WHEN_BOT_SIGNED_OUT.find((w) => w.id === botSignedOut)?.says} It waits a few minutes, in case the sign-in comes back by itself. A bot with no other account to go to carries on once you’ve signed in.
        </small>
      </div>
      <div className="ca-field">
        <span>When an agent asks to move its session</span>
        <Seg className="ca-settings-theme" label="When an agent asks to move its session" options={AGENT_MOVE} value={agentMove} onPick={(id) => id !== agentMove && saveSessions({ agent_move: id })} />
        <small>
          {AGENT_MOVE.find((m) => m.id === agentMove)?.says} Applies when an agent runs codealong session handoff me to switch accounts (for an MCP server or connector on another account, say). Respects boundaries and usage limits.
        </small>
      </div>
      <label className="ca-field ca-settings-check">
        <CheckBox checked={lifted} onChange={(on) => void onSave({ ...cfg, limits: { ...limits, continue_when_lifted: on } })} />
        <span>Carry on when the limit lifts</span>
        <small>When a session that stopped at its usage limit is still open where it stopped once the limit lifts, Codealong tells it to carry on. Claude Code may carry on by itself first; then it’s left as it is. Claude Code and Antigravity sessions, which say when their limit lifts.</small>
      </label>
      <label className="ca-field ca-settings-check">
        <CheckBox checked={limits.use_expiring_resets} onChange={(on) => void onSave({ ...cfg, limits: { ...limits, use_expiring_resets: on } })} />
        <span>Use a limit reset before it expires</span>
        <small>When an account holds a reset that puts its limits back to empty, Codealong uses it an hour before it would be lost. The account’s card in the usage bar opens a day before to say so, where you can use it sooner or let it expire. Codex accounts, for now.</small>
      </label>
      <label className="ca-field ca-settings-check">
        <CheckBox checked={continues} onChange={(on) => saveSessions({ continue_after_network_error: on })} />
        <span>Carry on after a network error</span>
        <small>When a session’s turn ends because it couldn’t reach its API, as happens when the machine sleeps with the lid closed or the network drops, Codealong tells it to carry on once the API can be reached again. Claude Code and Codex sessions, and Antigravity’s in its command line, for now.</small>
      </label>
      <label className="ca-field ca-settings-check">
        <CheckBox checked={signsIn} onChange={(on) => saveSessions({ continue_after_sign_in: on })} />
        <span>Carry on after signing in again</span>
        <small>When a session’s turn ends because its account’s sign-in was turned down, Codealong tells it to carry on once the account is signed in again. Most often the sign-in was renewed by itself a moment later; otherwise sign in from its chip in the usage bar, from Sign in on the session, or with /login in its box. Claude Code sessions, for now.</small>
      </label>
      <label className="ca-field ca-settings-check">
        <CheckBox checked={restarts} onChange={(on) => saveSessions({ continue_after_restart: on })} />
        <span>Carry on after Codealong restarts</span>
        <small>A session that runs in Codealong itself stops when Codealong quits, as it does for an update or a new build. When that cuts off a turn partway, Codealong tells the session to carry on once it’s back. Sessions in a terminal or another app aren’t affected when Codealong quits.</small>
      </label>
      <label className="ca-field ca-settings-check">
        <CheckBox checked={resumesAny} onChange={(on) => saveSessions({ resume_for_any_session: on })} />
        <span>Resume a stopped session for another session’s message</span>
        <small>
          When a session’s agent sends a message to one that has stopped (Claude Code ends a background job left idle for an hour), Codealong resumes it out of sight with the message, rather than nothing being sent. The session is told it had stopped and which session wrote, and the sender that it was resumed. Not one you archived or marked done, nor one that skips permission prompts (or may, as far as Codealong can tell) when the sender doesn’t.
        </small>
      </label>
      <label className="ca-field ca-settings-check">
        <CheckBox checked={resumes} disabled={resumesAny} onChange={(on) => saveSessions({ resume_for_sessions_it_started: on })} />
        <span>Resume a session for one it started, or the one that started it</span>
        <small>
          The same, only between a session and one its agent started with codealong start: the session that asked for the work hears of it, and the one doing it can be handed more. Part of the one above while that’s on.
        </small>
      </label>
      <label className="ca-field ca-settings-check">
        <CheckBox checked={resumesForPrs} onChange={(on) => saveSessions({ resume_for_pr_news: on })} />
        <span>Resume a stopped session for its pull request’s news</span>
        <small>
          When a pull request’s nudge (above) has news that asks for work (someone else’s comments or review, changes asked for, failing checks, a conflict) and the session it tells has stopped, Codealong resumes that session out of sight with it. Not for an approval, a merge or a close unless the pull request is watched, nor a session you archived or marked done, nor while another of the pull request’s sessions is running, which may have taken the work on.
        </small>
      </label>
      <div className="ca-field">
        <span>Hibernate idle sessions</span>
        <Seg className="ca-settings-theme" label="Hibernate idle sessions" options={hibernateOptions(hibernateAfter)} value={hibernateAfter} onPick={(id) => id !== hibernateAfter && saveSessions({ hibernate_after: id })} />
        <small>
          A session in a Ghostty, iTerm2, Terminal or Rex tab that has sat idle this long, with nothing typed there since the last prompt you sent it, has its tab closed, which ends its agent’s process and frees what that holds. A Claude Code background job is stopped, the tabs attached to it closing first. It stays in your lists, and opening it or replying to it resumes it in a new tab. Not one whose last reply may ask you something, that left a command running, whose helper is still at work, or whose tab you’re in. Sessions in tmux or in Codealong’s own terminals are left alone: Close idle sessions in the File menu closes them.
        </small>
      </div>
      <div className="ca-field">
        <span>Clean up after a done session</span>
        <Seg className="ca-settings-theme" label="Clean up after a done session" options={keepDoneWorktreesOptions(keepDone)} value={keepDone} onPick={(id) => id !== keepDone && saveSessions({ keep_done_worktrees: id })} />
        <small>
          Mark as done ends a session and archives it at once. The worktree made for it (a Claude Code background job’s, one Claude Code made for it, or one Codealong made) stays this long, so a session that comes back finds it as it was. Then it’s removed as Clean up worktree does it, only where nothing in it would be lost, and not while its pull request is open or another session there isn’t done. What Claude Code keeps of a background job, its record and scratch files, goes this long after the job finished, once its session is done, unless a git repository or worktree among those files has uncommitted files or commits on no remote. Its conversation stays.
        </small>
      </div>
    </fieldset>
  );
}

/** Where each review goes (config.rs `ReviewPost`), as the select offers it. */
const REVIEW_POSTS: (Profile & { id: ReviewPost; says: string })[] = [
  { id: 'draft', name: 'A draft review for you to finish', says: 'A review on your GitHub account with its comments on the lines they’re about, left as a draft that only you see. You finish it from the pull request’s box in Codealong or on GitHub, approving or asking for changes, and your review is still asked for until you do.' },
  { id: 'comment', name: 'A comment on the pull request', says: 'A comment from your GitHub account that names the agent it was reviewed with and the commit it read, each line comment under a link to its line. A comment leaves your review still asked for.' },
  { id: 'none', name: 'Nowhere: it stays in its session', says: 'Each review is in its session for you to read; nothing goes on GitHub but what’s submitted for you (below).' },
];

/** Where a review's session starts (config.rs `ReviewStart`, autoreview.rs `review_places`), as
 *  the select offers it, and how "can't start a review …" says it. */
const REVIEW_STARTS: (Profile & { id: ReviewStart; says: string; where: string })[] = [
  { id: 'no-terminal', name: 'Never in a terminal', where: 'without a terminal', says: 'Claude Code reviews under its background service, and Codex, OpenCode and Antigravity in Codealong, through their Agent Client Protocol adapters: no window opens, and one running in Codealong stops if Codealong quits. Cursor can do neither, so it doesn’t review.' },
  { id: 'codealong', name: 'In Codealong', where: 'in Codealong', says: 'Every reviewer runs in Codealong, through its account’s Agent Client Protocol adapter, Claude Code too: no window opens, and a review that’s running stops if Codealong quits.' },
  { id: 'background', name: 'In the background, as each account starts there', where: 'in the background', says: 'As the quick panel’s Background: Claude Code under its background service, Codex, OpenCode and Antigravity in Codealong, and Cursor in tmux with no window, which Show in opens (a terminal behind your windows without tmux, or with Run sessions in tmux set to Never).' },
  { id: 'terminal', name: 'In your terminal', where: 'in a terminal', says: 'Each review opens in your terminal to watch it in, a tab or a window as New terminals open as says (General), and comes forward when it starts.' },
];

/** What of the agent's verdict is submitted as your review (config.rs `ReviewSubmit`,
 *  autoreview.rs `to_submit`), as the select offers it. */
const SUBMITTED_FOR_YOU = 'Your draft review goes with it, comments and all, and the pull request leaves what waits on you. When the agent can’t tell, or your draft holds words of yours, it’s left for you. Never a merge.';
const REVIEW_SUBMITS: (Profile & { id: ReviewSubmit; says: string })[] = [
  { id: 'never', name: 'Never: you submit each one', says: 'Each review ends on what the agent would do: approve, ask for changes, or comment, which the pull request’s box suggests. You submit your review yourself, and the pull request waits on you until you do.' },
  { id: 'approve', name: 'Approve when it finds nothing to fix', says: `A pull request the agent would approve (minor points at most) is approved as you once its review is posted; one it would ask for changes on is left for you. ${SUBMITTED_FOR_YOU}` },
  { id: 'approve-or-request-changes', name: 'Approve, or request changes', says: `As the agent would: a pull request it would approve is approved as you once its review is posted, and where it would ask for changes, so do you, a request for changes that can block the merge until it’s approved. ${SUBMITTED_FOR_YOU}` },
  { id: 'approve-or-comment', name: 'Approve, or comment instead of requesting changes', says: `A pull request the agent would approve is approved as you once its review is posted; where it would ask for changes, its review goes as a comment from you instead, which reaches the author without blocking the merge. ${SUBMITTED_FOR_YOU}` },
  { id: 'request-changes', name: 'Request changes, never approve', says: `Where the agent would ask for changes, a request for changes goes from you once its review is posted, which can block the merge until it’s approved. A pull request it would approve is left for you to approve yourself. ${SUBMITTED_FOR_YOU}` },
  { id: 'comment', name: 'Comment instead of requesting changes, never approve', says: `Where the agent would ask for changes, its review goes as a comment from you once it’s posted, which reaches the author without blocking the merge. A pull request it would approve is left for you to approve yourself. ${SUBMITTED_FOR_YOU}` },
];

/** Settings › Automation: what Codealong does by itself, everywhere or for one repo's pull
 *  requests (repoSettings.ts). With a repo picked, the same fields show what goes for it and where
 *  each value comes from; a change is yours for that repo (`[repos."github.com/…"]`), and Reset
 *  goes back to the team's or everywhere's. Over them, the repo's team settings, read from its
 *  default branch: what they add, and what they suggest, to take with Use them. */
/** None, held: a new list each render would draw the menus again. */
const NO_PICKS: readonly AutoPick[] = [];

export function AutomationPane({ cfg, disabled, onSave, onReload, defaultPrompt, usage, now, lanes, teamFiles, focus }: PaneProps & { onReload: () => void; defaultPrompt: string; usage: Usage[]; now: number; lanes: Lane[]; teamFiles: TeamFile[]; focus: string | null }) {
  const choices = useMemo(() => repoChoices(lanes, cfg.repos, teamFiles), [lanes, cfg.repos, teamFiles]);
  const [repo, setRepo] = useState<string | null>(focus);
  // A worktree's menu asks for its repo while Settings is open. Followed as it renders: an effect
  // runs after the pane first shows too, and on a busy machine put back a repo picked by then.
  const [asked, setAsked] = useState(focus);
  if (asked !== focus) {
    setAsked(focus);
    setRepo(focus);
  }
  const [options, setOptions] = useState<StartOptions | null>(null);
  const all = useMemo(() => (options ? withLists(options) : []), [options]);
  useEffect(() => {
    // Without them the box says there are no accounts, and config.toml's choice stays as it is.
    startOptions()
      .then(setOptions)
      .catch(() => {});
  }, []);
  const mine = repo ? mineOf(cfg.repos, repo) : undefined;
  const file = repo ? teamFileOf(teamFiles, repo) : undefined;
  const team = file?.settings ?? undefined;
  const reviews = repo ? reviewsFor(cfg.reviews, mine) : reviewsEverywhere(cfg.reviews);
  const prs = repo ? pullRequestsFor(cfg.pull_requests, team, mine) : { ...PULL_REQUESTS_OFF, ...cfg.pull_requests };
  const saveMine = (slug: string, next: RepoCfg | undefined) => void onSave({ ...cfg, repos: withRepo(cfg.repos, slug, next) });
  const setReviews = (next: Partial<Omit<ReviewsCfg, 'own'>>) => (repo ? saveMine(repo, withReviews(mine, next)) : void onSave({ ...cfg, reviews: { ...reviews, ...next } }));
  const setOwn = (next: Partial<OwnReviewsCfg>) => (repo ? saveMine(repo, withOwn(mine, next)) : void onSave({ ...cfg, reviews: { ...reviews, own: { ...reviews.own, ...next } } }));
  const setPrs = (next: Partial<PullRequestsCfg>) => (repo ? saveMine(repo, withPullRequests(mine, next)) : void onSave({ ...cfg, pull_requests: { ...prs, ...next } }));
  const scope: Scope | undefined = repo ? { repo, source: (f) => sourceOf(f, mine, team), reset: (f) => saveMine(repo, without(mine, f)) } : undefined;
  const routingGroups: RoutingGroup[] = useMemo(
    () =>
      (cfg.routing?.groups ?? []).map((g) => ({
        name: g.name,
        strategy: g.strategy ?? 'usage',
        members: (g.members ?? []).map((m) => ({ account: m.account, model: m.model ?? '' })),
        // Whom it would start now, as the options were read: none for one just made here.
        picks: options?.groups?.find((x) => x.name === g.name)?.picks,
      })),
    [cfg.routing?.groups, options],
  );
  // A repo's reviews on Auto start from the group its project names (config.rs `auto_group`).
  const projectOfRepo = repo ? choices.find((c) => c.repo === repo)?.project : undefined;
  const autoGroup = (projectOfRepo ? cfg.projects.find((p) => p.name === projectOfRepo)?.default : undefined) || (cfg.routing?.auto ?? '');
  const autoPicks = (autoGroup ? routingGroups.find((g) => g.name === autoGroup)?.picks : options?.autoPicks) ?? NO_PICKS;
  return (
    <>
      <p className="ca-settings-lede">What Codealong does by itself: for your sessions when something stops them, and for your pull requests, everywhere or in one repo.</p>
      <RepoPicker repo={repo} choices={choices} onPick={setRepo} />
      {repo && <TeamSettings repo={repo} file={file} disabled={disabled} onTaken={onReload} />}
      <ReviewsField reviews={reviews} set={setReviews} setOwn={setOwn} scope={scope} team={team} disabled={disabled} defaultPrompt={defaultPrompt} all={all} usage={usage} now={now} groups={routingGroups} autoPicks={autoPicks} />
      <NudgeField prs={prs} set={setPrs} scope={scope} disabled={disabled} />
      <RerequestField prs={prs} set={setPrs} scope={scope} disabled={disabled} />
      <ReviewsFirstField prs={prs} set={setPrs} scope={scope} disabled={disabled} />
      {repo ? (
        <p className="ca-settings-lede">Usage limits and lost connections go the same in every repo: pick Everywhere to change them.</p>
      ) : (
        <>
          <LimitsField cfg={cfg} disabled={disabled} onSave={onSave} />
          <KeepConversationsField cfg={cfg} disabled={disabled} onReload={onReload} />
        </>
      )}
    </>
  );
}

/** The repo Automation shows, or none for everywhere. */
function RepoPicker({ repo, choices, onPick }: { repo: string | null; choices: { repo: string; team: boolean; mine: boolean }[]; onPick: (repo: string | null) => void }) {
  const profiles: Profile[] = [{ id: '', name: 'Everywhere' }, ...choices.map((c) => ({ id: c.repo, name: [c.repo, c.team && 'team settings', c.mine && 'yours'].filter(Boolean).join(' · ') }))];
  return (
    <div className="ca-field ca-settings-scope">
      <span>For</span>
      <ProfileSelect value={repo ?? ''} profiles={profiles} onChange={(id) => onPick(id || null)} />
      <small>{repo ? `What goes for ${repo}’s pull requests. What you change here is yours for this repo, over what goes everywhere and what its team sets.` : 'What goes for every repo, unless one has settings of its own: pick it to see them.'}</small>
    </div>
  );
}

/** A repo picked in Automation: where each value comes from, and Reset for one that's yours. */
interface Scope {
  repo: string;
  source: (field: Field) => Source;
  reset: (field: Field) => void;
}

const SOURCE_WORDS: Record<Source, string> = { repo: 'Yours here', team: 'Team', everywhere: 'Same as everywhere' };

/** Where a field's value comes from, with the repo picked; nothing for everywhere. */
function SourceTag({ field, scope }: { field: Field; scope?: Scope }) {
  if (!scope) return null;
  const from = scope.source(field);
  const title = from === 'repo' ? `Set for ${scope.repo} in your config.toml` : from === 'team' ? `${scope.repo}’s .codealong/config.toml sets this for its team` : 'As it goes everywhere';
  // The space keeps the label's words apart from the tag for a screen reader; without a repo
  // picked, the label is its words alone.
  return (
    <>
      {' '}
      <span className="ca-settings-source">
        <span className={cx('ca-settings-from', `is-${from}`)} title={title}>
          {SOURCE_WORDS[from]}
        </span>
        {from === 'repo' && (
          <button
            type="button"
            className="ca-linkbtn"
            title="Go back to what goes without your setting for this repo"
            onClick={(e) => {
              // Inside a label: the click is the button's, not the checkbox's.
              e.preventDefault();
              scope.reset(field);
            }}
          >
            Reset
          </button>
        )}
      </span>
    </>
  );
}

const VERDICT_WORDS: Record<Verdict, string> = { approve: 'an approval', 'request-changes': 'a request for changes', comment: 'a comment' };

/** A repo's team settings as its default branch has them: where they're from, why they aren't used
 *  when they aren't, and what they suggest, with Use them. */
function TeamSettings({ repo, file, disabled, onTaken }: { repo: string; file: TeamFile | undefined; disabled: boolean; onTaken: () => void }) {
  const [problem, setProblem] = useState<string | null>(null);
  const [taking, setTaking] = useState(false);
  if (!file) {
    return (
      <p className="ca-settings-lede">
        {repo} has no team settings. A <code className="ca-ic">.codealong/config.toml</code> in the repo shares them with everyone who works on it: words for every review, what an agent may submit, and what to suggest turning on.
      </p>
    );
  }
  const offers = offerWords(file);
  const take = () => {
    setTaking(true);
    setProblem(null);
    takeTeamSettings(file.repo, file.branch)
      .then(onTaken)
      .catch((e: unknown) => setProblem(errorText(e)))
      .finally(() => setTaking(false));
  };
  return (
    <section className="ca-settings-team" aria-label={`${repo}’s team settings`}>
      <div className="ca-settings-team-head">
        <Icon name="users" size={14} />
        <span>
          Team settings from <code className="ca-ic">.codealong/config.toml</code> on {file.branch} at <code className="ca-ic">{file.commit.slice(0, 7)}</code>
        </span>
        <Button size="sm" onClick={() => void openTeamFile(repo).catch((e: unknown) => setProblem(errorText(e)))}>
          Open file
        </Button>
      </div>
      {file.error && (
        <p className="ca-form-error" role="alert">
          They aren’t used: {file.error}
        </p>
      )}
      {file.skipped.length > 0 && <p className="ca-settings-team-note">Passed over, as this Codealong doesn’t know them: {file.skipped.join(', ')}.</p>}
      {file.settings && file.settings.neverSubmit.length > 0 && (
        <p className="ca-settings-team-note">The team never has {file.settings.neverSubmit.map((v) => VERDICT_WORDS[v]).join(' or ')} submitted for anyone, whatever Submit the agent’s review for you says.</p>
      )}
      {offers.length > 0 && (
        <div className="ca-settings-team-offer">
          <p>The team suggests:</p>
          <ul>
            {offers.map((w) => (
              <li key={w}>{w.charAt(0).toUpperCase() + w.slice(1)}</li>
            ))}
          </ul>
          {file.offersAsking && <p>{ASKING_SCOPE}</p>}
          <Button variant="primary" size="sm" disabled={disabled || taking} onClick={take}>
            Use them
          </Button>
        </div>
      )}
      {file.settings && offers.length === 0 && <p className="ca-settings-team-note">You have what the team suggests turning on, if anything. A change to the file goes for the team once it’s merged into {file.branch}.</p>}
      {problem && (
        <p className="ca-form-error" role="alert">
          {problem}
        </p>
      )}
    </section>
  );
}

/** What a repo's team adds after a reviewer's instructions, to read. */
function TeamWords({ repo, words }: { repo: string; words: string }) {
  if (!words.trim()) return null;
  return (
    <details className="ca-settings-teamwords">
      <summary>{repo}’s team adds this after it</summary>
      <div>{words}</div>
    </details>
  );
}

/** `[reviews]`: an agent reviews the pull requests that wait on your review, on the account and
 *  model picked, told what to do in the box under them (AgentPromptBox.tsx; Codealong's own
 *  instructions until you change them: `defaultPrompt`), its review put where you say
 *  (autoreview.rs). Only accounts that can start a review where `start` says are offered, and
 *  where reviews start goes for every repo, so it shows only without one picked. `reviews` is as
 *  it goes everywhere, or for the repo `scope` names, and `set` changes it there. */
function ReviewsField({ reviews, set, setOwn, scope, team, disabled, defaultPrompt, all, usage, now, groups, autoPicks }: { reviews: Reviews; set: (next: Partial<Omit<ReviewsCfg, 'own'>>) => void; setOwn: (next: Partial<OwnReviewsCfg>) => void; scope?: Scope; team?: TeamCfg; disabled: boolean; defaultPrompt: string; all: StartAccount[]; usage: Usage[]; now: number; groups: RoutingGroup[]; autoPicks: readonly AutoPick[] }) {
  const start = REVIEW_STARTS.find((s) => s.id === reviews.start) ?? REVIEW_STARTS[0];
  const accounts = all.filter((a) => reviewsRunIn(a, start.id));
  const post = REVIEW_POSTS.find((p) => p.id === reviews.post) ?? REVIEW_POSTS[0];
  const submit = REVIEW_SUBMITS.find((s) => s.id === reviews.submit) ?? REVIEW_SUBMITS[0];
  return (
    <fieldset className="ca-settings-fields" disabled={disabled}>
      <label className="ca-field ca-settings-check">
        <CheckBox checked={reviews.auto} onChange={(on) => set({ auto: on })} />
        <span>
          Review pull requests that wait on your review<SourceTag field="reviews.auto" scope={scope} />
        </span>
        <small>
          An agent reviews each open pull request that asks for your review, in a session of its own, and again when new commits come in while it still waits on you. It reads the pull request and the code around it and changes nothing. A pull request joins what waits on you once its
          review is done, and its card says where that stands. Off, an agent reviews one when you ask, with Review with… on the pull request: the same review, by the reviewer below, its review going as below.
        </small>
      </label>
      {reviews.auto && (
        <label className="ca-field ca-settings-check">
          <CheckBox checked={reviews.drafts} onChange={(on) => set({ drafts: on })} />
          <span>
            Review drafts that ask for your review too<SourceTag field="reviews.drafts" scope={scope} />
          </span>
          <small>Off, a draft is reviewed once it’s ready for review. Being assigned to a draft doesn’t ask for your review, so it isn’t reviewed either way.</small>
        </label>
      )}
      <div className="ca-field">
        <span>
          The reviewer<SourceTag field="reviews.reviewer" scope={scope} />
          {scope && scope.source('reviews.prompt') === 'repo' && <SourceTag field="reviews.prompt" scope={scope} />}
        </span>
        <AgentPromptBox
          accounts={accounts}
          groups={groups}
          autoPicks={autoPicks}
          usage={usage}
          now={now}
          account={reviews.account}
          model={reviews.model}
          effort={reviews.effort ?? ''}
          prompt={reviews.prompt}
          defaultPrompt={defaultPrompt}
          label="What the reviewer is told"
          hint="What to look for, and how"
          autoTitle="The account the quick panel’s Auto would start, picked again for each pull request: an account with room (or from Auto’s routing group), the one whose week resets soonest. Reviews keep to accounts that can start a session out of the way."
          autoSays={reviews.other_harness ? 'another harness' : undefined}
          defaultLabel="Use Codealong’s instructions"
          disabled={disabled}
          onAgent={(account, model, effort) => set({ account, model, effort })}
          onPrompt={(prompt) => set({ prompt })}
        />
        {scope && <TeamWords repo={scope.repo} words={team?.reviewInstructions ?? ''} />}
        <small>
          What it’s told: what to look for and how. It can start subagents of its own and combine what they find; in Claude Code, ask for the Task tool and name each one’s model. Codealong still tells it which pull request, where it’s written out, to change nothing, and how to lay out
          its last message so the review can be posted. <ReviewerRuns account={reviews.account} accounts={all} groups={groups} start={start} auto="Auto picks an account that can start one where reviews run." /> This is apart from the account new sessions start on.
        </small>
      </div>
      <label className="ca-field ca-settings-check">
        <CheckBox checked={reviews.other_harness} onChange={(on) => set({ other_harness: on })} />
        <span>
          Use another harness than the pull request’s when known<SourceTag field="reviews.other_harness" scope={scope} />
        </span>
        <small>
          When Auto or a routing group picks the reviewer, and a commit trailer (such as Co-Authored-By: Claude or Generated with Claude Code) or a session here says which harness wrote the pull request, it picks a reviewer of another harness whenever one can start a review.
        </small>
      </label>
      {!scope && (
        <label className="ca-field">
          <span>Where reviews run</span>
          <ProfileSelect value={start.id} profiles={REVIEW_STARTS} onChange={(id) => set({ start: id as ReviewStart })} />
          <small>{start.says} Reviews of your own pull requests, and Review with…, start there too, for every repo.</small>
        </label>
      )}
      <label className="ca-field">
        <span>
          Where each review goes<SourceTag field="reviews.post" scope={scope} />
        </span>
        <ProfileSelect value={reviews.post} profiles={REVIEW_POSTS} onChange={(id) => set({ post: id as ReviewPost })} />
        <small>{post.says}</small>
      </label>
      <label className="ca-field">
        <span>
          Submit the agent’s review for you<SourceTag field="reviews.submit" scope={scope} />
        </span>
        <ProfileSelect value={reviews.submit} profiles={REVIEW_SUBMITS} onChange={(id) => set({ submit: id as ReviewSubmit })} />
        <small>
          {submit.says}
          {scope && team && team.neverSubmit.length > 0 && ` In ${scope.repo}, its team never has ${team.neverSubmit.map((v) => VERDICT_WORDS[v]).join(' or ')} submitted for anyone.`}
        </small>
      </label>
      <label className="ca-field ca-settings-check">
        <CheckBox checked={reviews.verify} onChange={(on) => set({ verify: on })} />
        <span>
          Verify findings before posting or handing back<SourceTag field="reviews.verify" scope={scope} />
        </span>
        <small>Runs a read-only critic pass over each review’s findings to drop false positives, already-handled edge cases, and style nits before drafting on GitHub or notifying your session.</small>
      </label>
      <OwnReviewsField own={reviews.own} setOwn={setOwn} scope={scope} team={team} accounts={accounts} all={all} groups={groups} autoPicks={autoPicks} start={start} defaultPrompt={defaultPrompt} usage={usage} now={now} disabled={disabled} />
    </fieldset>
  );
}

/** Where the reviewer named runs (`reviewsRunIn`), or that it can't start a review where reviews
 *  run, which has its reviews fail until one or the other changes; for a routing group, which of
 *  its accounts can't (`groupReviewWords`); `auto` without one named. */
function ReviewerRuns({ account, accounts, groups, start, auto }: { account: string; accounts: StartAccount[]; groups: RoutingGroup[]; start: (typeof REVIEW_STARTS)[number]; auto: string }) {
  const group = groups.find((g) => g.name === account);
  if (group) return <>{groupReviewWords(group, accounts, start.id, start.where)}</>;
  const named = accounts.find((a) => a.name === account);
  if (!named) return <>{auto}</>;
  const runs = reviewsRunIn(named, start.id);
  return <>{runs ? `It runs ${runs}.` : `${named.name} can’t start a review ${start.where}: pick another reviewer, or change where reviews run.`}</>;
}

/** How many reviews are handed back by themselves, as the engine holds to it: `max_rounds` for a
 *  pull request, and twice that in a row for a session across its repo's (autoreview/own.rs
 *  `session_backstop`); 0 is no limit. */
export function handBackCap(rounds: number): string {
  if (rounds === 0) return ', with no limit on automatic rounds';
  return `: at most ${rounds} automatic round${rounds === 1 ? '' : 's'} per pull request, and ${rounds * 2} in a row to one session`;
}

/** `[reviews.own]`: the pull requests your sessions open, each reviewed by an agent on another
 *  model or provider than its primary session, its review kept here and handed back to that
 *  session (autoreview.rs). The reviewer is the same box as the one above, among the same
 *  accounts (`accounts`, of `all`), and runs where reviews run (`start`). */
function OwnReviewsField({ own, setOwn, scope, team, accounts, all, groups, autoPicks, start, defaultPrompt, usage, now, disabled }: { own: Required<OwnReviewsCfg>; setOwn: (next: Partial<OwnReviewsCfg>) => void; scope?: Scope; team?: TeamCfg; accounts: StartAccount[]; all: StartAccount[]; groups: RoutingGroup[]; autoPicks: readonly AutoPick[]; start: (typeof REVIEW_STARTS)[number]; defaultPrompt: string; usage: Usage[]; now: number; disabled?: boolean }) {
  return (
    <>
      <label className="ca-field ca-settings-check">
        <CheckBox checked={own.auto} onChange={(on) => setOwn({ auto: on })} />
        <span>
          Review the pull requests your sessions open<SourceTag field="own.auto" scope={scope} />
        </span>
        <small>
          An agent on another model reviews each open pull request a session of yours opened here, in a session of its own, and again when new commits come in. It reads the pull request and the code around it and changes nothing. Its review stays in Codealong, in the pull request’s Review
          tab: nothing goes on GitHub.
        </small>
      </label>
      {own.auto && (
        <>
          <div className="ca-field">
            <span>
              Reviewer of your pull requests<SourceTag field="own.reviewer" scope={scope} />
              {scope && scope.source('own.prompt') === 'repo' && <SourceTag field="own.prompt" scope={scope} />}
            </span>
            <AgentPromptBox
              accounts={accounts}
              groups={groups}
              autoPicks={autoPicks}
              usage={usage}
              now={now}
              account={own.account}
              model={own.model}
              effort={own.effort ?? ''}
              prompt={own.prompt}
              defaultPrompt={defaultPrompt}
              label="What the reviewer of your pull requests is told"
              hint="What to look for, and how"
              autoTitle="An account of another harness than each pull request’s primary session, picked as the quick panel’s Auto picks among them, so another model reads what one wrote. One of the same harness only when no other can start."
              autoSays={own.other_harness ? 'another harness' : undefined}
              defaultLabel="Use Codealong’s instructions"
              disabled={disabled}
              onAgent={(account, model, effort) => setOwn({ account, model, effort })}
              onPrompt={(prompt) => setOwn({ prompt })}
            />
            {scope && <TeamWords repo={scope.repo} words={team?.ownReviewInstructions ?? ''} />}
            <small>
              <ReviewerRuns account={own.account} accounts={all} groups={groups} start={start} auto="Auto picks an account of another harness than each pull request’s primary session, among those that can start one where reviews run: Codex reviews what Claude Code wrote, say." /> Pick one with its model to have that review every one.
            </small>
          </div>
          <label className="ca-field ca-settings-check">
            <CheckBox checked={own.other_harness} onChange={(on) => setOwn({ other_harness: on })} />
            <span>
              Use another harness than the pull request’s primary session<SourceTag field="own.other_harness" scope={scope} />
            </span>
            <small>
              When Auto or a routing group picks the reviewer, it keeps off the harness of the pull request’s primary session (or the one its commit trailer names) whenever another harness can start a review.
            </small>
          </label>
          <label className="ca-field ca-settings-check">
            <CheckBox checked={own.send} onChange={(on) => setOwn({ send: on })} />
            <span>
              Hand each review to the pull request’s primary session<SourceTag field="own.send" scope={scope} />
            </span>
            <small>
              Once that session runs here and doesn’t wait on you, reviews that request changes are sent to it{handBackCap(own.max_rounds)}. Off, send one from the pull request’s Reviews tab.
            </small>
          </label>
          {own.send && (
            <label className="ca-field ca-settings-check">
              <CheckBox checked={own.send_comments} onChange={(on) => setOwn({ send_comments: on })} />
              <span>
                Hand back comment-only reviews too<SourceTag field="own.send_comments" scope={scope} />
              </span>
              <small>Off, reviews that only leave comments stay in the Reviews tab to send by hand instead of interrupting the session.</small>
            </label>
          )}
          <label className="ca-field ca-settings-check">
            <CheckBox checked={own.drafts} onChange={(on) => setOwn({ drafts: on })} />
            <span>
              Review your draft pull requests too<SourceTag field="own.drafts" scope={scope} />
            </span>
            <small>Off, a pull request of yours is reviewed once it’s ready for review.</small>
          </label>
        </>
      )}
    </>
  );
}


/** `[pull_requests] nudge_by_default`: every open PR of yours tells its primary session (board.rs
 *  `pr_primary`) what happens on it, unless its own switch is off (nudges.rs). `prs` is as it goes everywhere,
 *  or for the repo `scope` names. */
function NudgeField({ prs, set, scope, disabled }: { prs: Required<PullRequestsCfg>; set: (next: Partial<PullRequestsCfg>) => void; scope?: Scope; disabled: boolean }) {
  const about = NUDGE_ABOUT.find((n) => n.id === nudgeKind(prs.nudge_about)) ?? NUDGE_ABOUT[0];
  const everything = about.id === 'everything';
  // Everything tells of a merge already: picking less from it starts without one.
  const merges = !everything && nudgeMerges(prs.nudge_about);
  return (
    <fieldset className="ca-settings-fields" disabled={disabled}>
      <label className="ca-field ca-settings-check">
        <CheckBox checked={prs.nudge_by_default} onChange={(on) => set({ nudge_by_default: on })} />
        <span>
          Nudge a pull request’s primary session<SourceTag field="prs.nudge_by_default" scope={scope} />
        </span>
        <small>
          For every open pull request of yours, its primary session is sent a message from Codealong when something happens on it (below), so it takes it from there. That’s the one picked under Primary session in its menu, else the one that pushed to its branch most, the one that
          opened it winning a tie; when it has more than one session, its card tags that one Primary. Its other sessions aren’t told. The message never asks it to merge: it merges only if you asked it to. A pull request’s own switch, on its card, wins over this. Off, a pull request nudges nobody until you turn it on there, or an agent does with <code>codealong pr nudge</code>.
        </small>
      </label>
      <label className="ca-field">
        <span>
          What a nudge tells it about<SourceTag field="prs.nudge_about" scope={scope} />
        </span>
        <ProfileSelect value={about.id} profiles={NUDGE_ABOUT} onChange={(id) => set({ nudge_about: withMerges(id as NudgeAbout, merges) })} />
        <small>{about.says} This holds for every pull request with its nudge on, by this switch or its own.</small>
      </label>
      <label className="ca-field ca-settings-check">
        <CheckBox checked={everything || merges} disabled={everything} onChange={(on) => set({ nudge_about: withMerges(about.id, on) })} />
        <span>Also when it’s merged</span>
        <small>
          {everything
            ? 'Everything that happens on it has its merge already.'
            : 'When it’s merged, by you or anyone else, the session is told so, and that nothing more is wanted on it, so it can wrap its work up. Not when it’s closed without being merged, and a session that has stopped isn’t resumed for it.'}
        </small>
      </label>
      <label className="ca-field ca-settings-check">
        <CheckBox checked={prs.triage_nudges} onChange={(on) => set({ triage_nudges: on })} />
        <span>
          Triage updates with a helper first<SourceTag field="prs.triage_nudges" scope={scope} />
        </span>
        <small>Batches bursts, skips bot chatter, and runs a read-only side copy of the session to check CI logs and review comments before notifying or waking the main session.</small>
      </label>
    </fieldset>
  );
}

/** `[pull_requests] rerequest_after_fixes`: a reviewer who asked for changes on a PR of yours is
 *  asked to review it again once commits came after their last word and nothing was said of them
 *  (rerequest.rs). */
function RerequestField({ prs, set, scope, disabled }: { prs: Required<PullRequestsCfg>; set: (next: Partial<PullRequestsCfg>) => void; scope?: Scope; disabled: boolean }) {
  return (
    <fieldset className="ca-settings-fields" disabled={disabled}>
      <label className="ca-field ca-settings-check">
        <CheckBox checked={prs.rerequest_after_fixes} onChange={(on) => set({ rerequest_after_fixes: on })} />
        <span>
          Ask for a re-review once fixes are pushed<SourceTag field="prs.rerequest_after_fixes" scope={scope} />
        </span>
        <small>
          When a reviewer asked for changes on a pull request of yours, commits came after their last word, and nobody has said so on it, Codealong asks them to review it again, as you, as GitHub’s Re-request review does. GitHub tells a reviewer of that, and their agent picks it up; it
          doesn’t tell them of a push. It waits until the pull request has been quiet for ten minutes and its sessions have finished their turn, so a run of fixes is asked about once.
        </small>
      </label>
    </fieldset>
  );
}

/** `[pull_requests] reviews_first`: the pull requests that wait on your review come ahead of the
 *  sessions that need you in what waits on you (queue.ts `byPlace`). */
function ReviewsFirstField({ prs, set, scope, disabled }: { prs: Required<PullRequestsCfg>; set: (next: Partial<PullRequestsCfg>) => void; scope?: Scope; disabled: boolean }) {
  return (
    <fieldset className="ca-settings-fields" disabled={disabled}>
      <label className="ca-field ca-settings-check">
        <CheckBox checked={prs.reviews_first} onChange={(on) => set({ reviews_first: on })} />
        <span>
          Put reviews before sessions that need you<SourceTag field="prs.reviews_first" scope={scope} />
        </span>
        <small>
          Pull requests that wait on your review come first in what waits on you, in the notch, the waiting window and the quick panel, ahead of everything else. Off, they come where Settings › Queue puts them. A session you moved to the top still comes
          first.
        </small>
      </label>
    </fieldset>
  );
}

/** What a nudge tells of (config.rs `NudgeAbout`, nudges.rs `keep`), as the select offers it; a
 *  merge is the box below it (prStatus.ts `withMerges`). */
const NUDGE_ABOUT: (Profile & { id: NudgeAbout; says: string })[] = [
  { id: 'everything', name: 'Everything that happens on it', says: 'When someone else reviews it, asks for changes or comments, when it’s approved, merged or closed, and when its checks fail or its branch comes to conflict with its base.' },
  { id: 'feedback', name: 'Only comments and requests for changes', says: 'Only when someone else comments on it, asks for changes, or reviews it with something to say, so it can work their feedback in. Never for an approval or a close, nor for failing checks or conflicts.' },
  { id: 'feedback-and-checks', name: 'Comments, requests for changes, checks and conflicts', says: 'When someone else comments on it, asks for changes, or reviews it with something to say, and when its checks fail or its branch comes to conflict with its base: what asks for work. Never for an approval or a close.' },
];

