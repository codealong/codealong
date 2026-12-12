// Routing pane: routing groups, strategy, buffer, account membership, and default model choices.

import { useEffect, useMemo, useRef, useState } from 'react';
import { startOptions } from '../../api';
import { outerOf, outsideMembers } from '../../boundary';
import { choices, decisionsOf, forGroup } from '../../decisions';
import { reorderKey } from '../../mainKeys';
import { reviewsEverywhere } from '../../repoSettings';
import { BUFFER, effortPhrase, modelName, withGroupRenamed, withLists } from '../../start';
import type { Config, GroupMemberCfg, Profile, RoutingCfg, RoutingGroupCfg, RoutingStrategy, SignIn, StartAccount, Usage } from '../../types';
import { AgentMenu, type AgentPick } from '../AgentMenu';
import { Button, CheckBox, cx, Dialog, ReorderHint, Seg } from '../primitives';
import { ProfileSelect } from '../ProfileSelect';
import { useSort } from '../useSort';
import type { PaneProps } from './shared';

const ROUTING_STRATEGIES: { id: RoutingStrategy; label: string; says: string }[] = [
  { id: 'usage', label: 'Most room', says: 'Picks the account whose weekly limit resets soonest, or that has the most room under its usage cap.' },
  { id: 'pace', label: 'Pace', says: 'Balances starts by the burn rate needed to spend each account’s remaining room before its reset, factoring in 5-hour headroom and active sessions.' },
  { id: 'alternate-harness', label: 'Alternate harnesses', says: 'Rotates across harnesses (Claude Code, Codex, OpenCode…), picking the least-recently-used harness and the account with the most room in it.' },
  { id: 'round-robin', label: 'Round robin', says: 'Rotates evenly across every roomy account in the group, least-recently-used first.' },
  { id: 'fallback', label: 'Fallback', says: 'Starts on the first account in the order below until it gets within the room kept for running sessions of its usage cap, then the next. Once every one is that close, the one with the most room.' },
];

/** `members` with the one at `at` moved `by` places in the order they're tried; as they are when
 *  it can't go further. */
export function movedMember(members: GroupMemberCfg[], at: number, by: -1 | 1): GroupMemberCfg[] {
  if (at < 0 || at >= members.length || at + by < 0 || at + by >= members.length) return members;
  const next = [...members];
  [next[at], next[at + by]] = [next[at + by], next[at]];
  return next;
}

/** A member on a group's card: its account, and the model and effort it names. */
function memberWords(m: GroupMemberCfg, models: { id: string; label: string }[]): string {
  const on = [m.model ? modelName(m.model, models) : null, m.effort ? effortPhrase(m.effort) : null].filter(Boolean);
  return on.length > 0 ? `${m.account} (${on.join(', ')})` : m.account;
}

/** A member as config.toml has it: no model for Auto's, no effort for the account's own. */
function memberOf(p: AgentPick): GroupMemberCfg {
  return { account: p.account, model: p.model ?? '', effort: p.effort ?? '' };
}

/** The choices for the room kept below each usage cap, with a value typed in config.toml too. */
function bufferOptions(current: number): Profile[] {
  const pcts = [...new Set([0, 2, BUFFER, 10, 15, 20, current])].sort((a, b) => a - b);
  return pcts.map((p) => ({ id: String(p), name: p === 0 ? 'None: up to the usage cap' : p === BUFFER ? `${p}% (default)` : `${p}%` }));
}

interface RoutingGroupDraft {
  original: string | null;
  name: string;
  strategy: RoutingStrategy;
  members: GroupMemberCfg[];
  useForAuto: boolean;
  useForReviews: boolean;
  useForOwnReviews: boolean;
  /** A boundary's decision model, '' for Jev's (one that names none); null for a group that
   *  isn't a boundary, which names none. */
  decisions?: string | null;
}

/** The groups once `draft` is saved, with the one it saves as (`entry`) and the boundary group
 *  that one is inside, by the members the draft has now. What the form doesn't show (whether it's
 *  a boundary) stays as config.toml has it. A group inside another names no decision model of its
 *  own, the outer one's reading its members' sessions (boundary.rs `outer_of`), so it saves
 *  without one, a line written by hand included. */
export function draftedGroups(groups: RoutingGroupCfg[], draft: RoutingGroupDraft): { entry: RoutingGroupCfg; groups: RoutingGroupCfg[]; outer?: RoutingGroupCfg } {
  const was = groups.find((g) => g.name === draft.original);
  const placed = (e: RoutingGroupCfg) => (draft.original ? groups.map((g) => (g.name === draft.original ? e : g)) : [...groups, e]);
  const group: RoutingGroupCfg = { ...was, name: draft.name.trim(), strategy: draft.strategy, members: draft.members };
  const outer = outerOf(placed(group), group);
  const decisions = outer ? { decisions: undefined } : draft.decisions != null ? { decisions: draft.decisions || null } : {};
  const entry = { ...group, ...decisions };
  return { entry, groups: placed(entry), outer };
}

/** Modal editor for adding or editing a routing group, keeping Save group / Cancel apart from
 *  Settings' Done button and keeping the draft open when saving fails. */
function RoutingGroupDialog({
  cfg,
  draft,
  setDraft,
  offered,
  usage,
  now,
  disabled,
  saving,
  error,
  onClose,
  onSubmit,
}: {
  cfg: Config;
  draft: RoutingGroupDraft;
  setDraft: React.Dispatch<React.SetStateAction<RoutingGroupDraft | null>>;
  offered: StartAccount[];
  usage: Usage[];
  now: number;
  disabled: boolean;
  saving: boolean;
  error: string | null;
  onClose: () => void;
  onSubmit: () => void;
}) {
  const fallback = draft.strategy === 'fallback';
  // A boundary group inside another, with the members it has now, goes by that one's decision
  // model (boundary.rs `group_of`).
  const { outer } = draftedGroups(cfg.routing?.groups ?? [], draft);
  // A line of its own written by hand, which config check turns down: until it's out, its
  // members' sessions go to no model (boundary.rs `decisions`), and saving takes it out.
  const ownLine = outer && draft.decisions && draft.decisions !== (outer.decisions?.trim() || 'jev') ? draft.decisions : null;
  // A member dragged up or down the group's list goes there, whatever the strategy: a fallback
  // group tries them in that order.
  const membersList = useRef<HTMLDivElement>(null);
  const sort = useSort<GroupMemberCfg>(
    membersList,
    '.ca-routing-member',
    'y',
    () => {},
    (members) => setDraft((d) => d && { ...d, members }),
  );
  const locked = disabled || saving;
  return (
    <Dialog
      lifted
      className="ca-routingdlg"
      title={draft.original ? `Edit ${draft.original}` : 'New routing group'}
      busy={saving}
      onClose={onClose}
      onSubmit={onSubmit}
      foot={
        <>
          <Button variant="ghost" size="sm" onClick={onClose} disabled={saving}>
            Cancel
          </Button>
          <Button variant="primary" size="sm" type="submit" disabled={locked || !draft.name.trim()}>
            {draft.original ? 'Save group' : 'Add group'}
          </Button>
        </>
      }
    >
      <div className="ca-dialog-body ca-routingdlg-body">
        <fieldset className="ca-settings-fields" disabled={locked}>
        <label className="ca-field">
          <span>Name</span>
          <input value={draft.name} autoFocus={!draft.original} placeholder="reviewers" spellCheck={false} autoCapitalize="off" autoCorrect="off" disabled={locked} onChange={(e) => setDraft({ ...draft, name: e.target.value })} />
          <small>Shown in the quick panel’s agent menu and in the reviewer model select.</small>
        </label>
        <div className="ca-field">
          <span>Strategy</span>
          <Seg label="Strategy" options={ROUTING_STRATEGIES.map((s) => ({ id: s.id, label: s.label }))} value={draft.strategy} disabled={locked} onPick={(strategy) => setDraft({ ...draft, strategy })} />
          <small>{ROUTING_STRATEGIES.find((s) => s.id === draft.strategy)?.says}</small>
        </div>
        <div className="ca-field">
          <span>Accounts in this group</span>
          <small>
            {draft.members.length === 0 ? (
              'None added: every enabled account that can start a session, each on Auto’s model, in the order Accounts lists them.'
            ) : fallback ? (
              <>
                Tried in this order.{draft.members.length > 1 && <> <ReorderHint /></>}
              </>
            ) : (
              'An account can be here more than once, on different models.'
            )}
          </small>
          {draft.members.length > 0 && (
            <div ref={membersList} className={cx('ca-routing-members', sort.sorting && 'is-sorting')}>
              {draft.members.map((m, i) => {
                const drag = draft.members.length > 1 && !locked ? sort.sortProps(i, draft.members) : null;
                // Its agent menu opens inside the row, and a press or a key there is the menu's.
                const inMenu = (target: EventTarget) => target instanceof Element && !!target.closest('.ca-picker');
                return (
                  <div
                    key={i}
                    className={cx('ca-routing-member', drag?.className)}
                    style={drag?.style}
                    onPointerDown={drag ? (e) => !inMenu(e.target) && drag.onPointerDown(e) : undefined}
                    onKeyDown={(e) => {
                      // ⌃⌘↑ ⌃⌘↓ on any of its buttons.
                      const by = drag ? reorderKey(e.nativeEvent) : 0;
                      if (!by || inMenu(e.target)) return;
                      const next = movedMember(draft.members, i, by);
                      if (next === draft.members) return;
                      e.preventDefault();
                      // The keyboard goes with the member: the same button in its row at its new place.
                      const at = Array.from(e.currentTarget.querySelectorAll('button')).indexOf(e.target as HTMLButtonElement);
                      setDraft({ ...draft, members: next });
                      requestAnimationFrame(() => membersList.current?.children[i + by]?.querySelectorAll('button')[at]?.focus());
                    }}
                  >
                    <div className="ca-routing-member-start">
                      <AgentMenu
                        accounts={offered}
                        usage={usage}
                        now={now}
                        value={{ account: m.account, model: m.model?.trim() || null, effort: m.effort?.trim() || null }}
                        title={`What ${m.account} starts on in this group`}
                        disabled={locked}
                        onPick={(p) => setDraft({ ...draft, members: draft.members.map((x, j) => (j === i ? memberOf(p) : x)) })}
                      />
                    </div>
                    <div className="ca-routing-member-end">
                      <Button variant="ghost" size="sm" icon="x" aria-label={`Take ${m.account} out of the group`} title="Take out" disabled={locked} onClick={() => setDraft({ ...draft, members: draft.members.filter((_, j) => j !== i) })} />
                    </div>
                  </div>
                );
              })}
            </div>
          )}
          <div className="ca-routing-member">
            <AgentMenu accounts={offered} usage={usage} now={now} value={null} label="Add account" icon="plus" title="Add an account to the group, on a model" disabled={locked || offered.length === 0} onPick={(p) => setDraft({ ...draft, members: [...draft.members, memberOf(p)] })} />
          </div>
        </div>
        {outer ? (
          <div className="ca-field">
            <span>Decision model</span>
            <small>
              Its members’ sessions go by the decision model of {outer.name}, the boundary group it’s inside ({forGroup(outer) ?? 'none'}): change it there.
              {ownLine && ` Its own line in config.toml says ${ownLine}, which config check turns down: until it’s out they go to no model, and saving the group takes it out.`}
              {ownLine === 'none' && forGroup(outer) && ` To keep them from every model, set ${outer.name}’s to none first.`}
            </small>
          </div>
        ) : draft.decisions != null && (
          <label className="ca-field">
            <span>Decision model</span>
            <ProfileSelect value={draft.decisions || 'jev'} profiles={choices(decisionsOf(cfg), false)} onChange={(id) => setDraft({ ...draft, decisions: id === 'jev' ? '' : id })} />
            <small>The one model its members’ sessions’ words may go to, whatever the default or their project says: Jev unless you pick another. Where their project chose another, they go to none.</small>
          </label>
        )}
        <div className="ca-field">
          <span>Use this group for</span>
          <small>The same settings as Auto routing above and the reviewers in Automation: checking one here picks this group there.</small>
          <label className="ca-check">
            <CheckBox checked={draft.useForAuto} disabled={locked} onChange={(on) => setDraft({ ...draft, useForAuto: on })} />
            <span>New sessions on Auto</span>
          </label>
          <label className="ca-check">
            <CheckBox checked={draft.useForReviews} disabled={locked} onChange={(on) => setDraft({ ...draft, useForReviews: on })} />
            <span>Reviews of pull requests that wait on your review</span>
          </label>
          <label className="ca-check">
            <CheckBox checked={draft.useForOwnReviews} disabled={locked} onChange={(on) => setDraft({ ...draft, useForOwnReviews: on })} />
            <span>Reviews of pull requests your sessions open</span>
          </label>
        </div>
        </fieldset>
      </div>
      {error && (
        <p className="ca-routingdlg-error ca-form-error" role="alert">
          {error}
        </p>
      )}
    </Dialog>
  );
}

/** Settings › Routing (`[routing]`): routing groups (`[[routing.groups]]`) that Auto,
 *  `codealong start`, and automatic reviews can pick from, which group `Auto` delegates to
 *  when starting new sessions, and Jev's routing instructions (`[routing] prompt`). */
export function RoutingPane({ cfg, disabled, onSave, usage, now, signIns, saveError = null, onClearError }: PaneProps & { usage: Usage[]; now: number; signIns: SignIn[]; saveError?: string | null; onClearError?: () => void }) {
  const [all, setAll] = useState<StartAccount[]>([]);
  useEffect(() => {
    // Without them, members are added from config.toml's accounts, on Auto's model (`offered`).
    startOptions()
      .then((o) => setAll(withLists(o)))
      .catch(() => {});
  }, []);
  // The accounts a member is added from: the start options' (where each starts, its models and
  // efforts), else config.toml's that are on, with none of those.
  const offered = useMemo<StartAccount[]>(
    () => (all.length > 0 ? all : cfg.accounts.filter((a) => !a.disabled).map((a) => ({ name: a.name, harness: a.harness, chosen: null, defaultModel: null, places: [{ place: 'terminal', label: 'Terminal' }], unavailable: null }))),
    [all, cfg.accounts],
  );
  const routing: RoutingCfg = cfg.routing ?? {};
  const groups: RoutingGroupCfg[] = routing.groups ?? [];
  const buffer = routing.buffer ?? BUFFER;
  const reviews = reviewsEverywhere(cfg.reviews);
  const allModels = useMemo(() => all.flatMap((a) => a.models ?? []).filter((m, i, arr) => arr.findIndex((x) => x.id === m.id) === i), [all]);
  const [draft, setDraft] = useState<RoutingGroupDraft | null>(null);
  const [saving, setSaving] = useState(false);
  const [promptDraft, setPromptDraft] = useState(routing.prompt ?? '');
  useEffect(() => setPromptDraft(routing.prompt ?? ''), [routing.prompt]);
  const saveRouting = (next: RoutingCfg) => void onSave({ ...cfg, routing: next });
  const autoProfiles: Profile[] = [
    { id: '', name: 'First harness with room (default)' },
    ...groups.map((g) => ({ id: g.name, name: `Group: ${g.name}` })),
  ];
  const openDraft = (next: RoutingGroupDraft) => {
    onClearError?.();
    setDraft(next);
  };
  const closeDraft = () => {
    onClearError?.();
    setDraft(null);
  };
  const submitGroup = async () => {
    if (!draft || !draft.name.trim() || saving) return;
    const { entry, groups: nextGroups } = draftedGroups(groups, draft);
    const nextAuto = draft.useForAuto ? entry.name : draft.original && routing.auto === draft.original ? '' : routing.auto;
    const wasReviewGroup = !!draft.original && reviews.account === draft.original;
    const nextReviewAcct = draft.useForReviews ? entry.name : wasReviewGroup ? '' : reviews.account;
    const nextReviewModel = draft.useForReviews ? (wasReviewGroup ? reviews.model : '') : wasReviewGroup ? '' : reviews.model;
    // A group's members name their own effort.
    const nextReviewEffort = draft.useForReviews || wasReviewGroup ? '' : reviews.effort;
    const wasOwnGroup = !!draft.original && reviews.own.account === draft.original;
    const nextOwnAcct = draft.useForOwnReviews ? entry.name : wasOwnGroup ? '' : reviews.own.account;
    const nextOwnModel = draft.useForOwnReviews ? (wasOwnGroup ? reviews.own.model : '') : wasOwnGroup ? '' : reviews.own.model;
    const nextOwnEffort = draft.useForOwnReviews || wasOwnGroup ? '' : reviews.own.effort;
    setSaving(true);
    const ok = await onSave({
      ...cfg,
      routing: { ...routing, auto: nextAuto, groups: nextGroups },
      projects: draft.original ? withGroupRenamed(cfg.projects, draft.original, entry.name) : cfg.projects,
      reviews: {
        ...reviews,
        account: nextReviewAcct,
        model: nextReviewModel,
        effort: nextReviewEffort,
        own: { ...reviews.own, account: nextOwnAcct, model: nextOwnModel, effort: nextOwnEffort },
      },
    });
    setSaving(false);
    if (ok) setDraft(null);
  };
  return (
    <>
      <div className="ca-settings-intro">
        <h3>Routing</h3>
        <p>How Codealong picks an account and model when starting new sessions on Auto, running automatic pull request reviews, or suggesting an agent in the quick panel.</p>
      </div>
      <fieldset className="ca-settings-fields" disabled={disabled}>
        <label className="ca-field">
          <span>Auto routing for new sessions</span>
          <ProfileSelect value={routing.auto ?? ''} profiles={autoProfiles} onChange={(auto) => saveRouting({ ...routing, auto })} />
          <small>Which rule Auto uses in the quick panel and in codealong start when no account or group is named (and for reviews left on Auto). To use a different routing group for reviews, check it on the group below, or pick that group on the reviewer in Automation.</small>
        </label>
        <label className="ca-field">
          <span>Room kept for running sessions</span>
          <ProfileSelect value={String(buffer)} profiles={bufferOptions(buffer)} onChange={(b) => saveRouting({ ...routing, buffer: Number(b) === BUFFER ? null : Number(b) })} />
          <small>How close to its usage cap an account gets before Auto stops favoring it for its soonest weekly reset, and a fallback group moves on to its next account. What’s left is for the sessions already running there. Each account’s usage cap is in Accounts (90% when not set).</small>
        </label>
        <div className="ca-field">
          <span>Routing groups</span>
          <small>Named pools of accounts and models that can alternate between harnesses, rotate round-robin, pick by usage room, or go through them in order, while passing over accounts at their usage cap.</small>
          {groups.length > 0 && (
            <div className="ca-settings-cards">
              {groups.map((g) => {
                const strat = ROUTING_STRATEGIES.find((s) => s.id === (g.strategy ?? 'usage')) ?? ROUTING_STRATEGIES[0];
                const outer = outerOf(groups, g);
                const membersWord =
                  (g.members ?? []).length === 0
                    ? 'All enabled accounts'
                    : (g.members ?? []).map((m) => memberWords(m, allModels)).join(g.strategy === 'fallback' ? ' → ' : ', ');
                return (
                  <div key={g.name} className="ca-ucard">
                    <div className="ca-ucard-head">
                      <span className="ca-ucard-name">{g.name}</span>
                      <span className="ca-ucard-plan">{strat.label} · {membersWord}</span>
                      {g.boundary && <span className="ca-tag">{outer ? `Boundary inside ${outer.name}` : 'Boundary'} · decisions: {forGroup(outer ?? g) ?? 'none'}</span>}
                      {routing.auto === g.name && <span className="ca-tag is-ok">New sessions (Auto)</span>}
                      {reviews.account === g.name && <span className="ca-tag is-ok">PR reviews</span>}
                      {reviews.own.account === g.name && <span className="ca-tag is-ok">Your PR reviews</span>}
                    </div>
                    {outsideMembers(g, signIns).map((o) => (
                      <p key={o.account} className="ca-acct-note">
                        {o.why}
                      </p>
                    ))}
                    <div className="ca-acct-actions">
                      <Button
                        variant="ghost"
                        size="sm"
                        onClick={() =>
                          openDraft({
                            original: g.name,
                            name: g.name,
                            strategy: g.strategy ?? 'usage',
                            members: g.members ?? [],
                            useForAuto: routing.auto === g.name,
                            useForReviews: reviews.account === g.name,
                            useForOwnReviews: reviews.own.account === g.name,
                            decisions: g.boundary ? (g.decisions?.trim() ?? '') : null,
                          })
                        }
                      >
                        Edit
                      </Button>
                      <Button
                        variant="ghost"
                        size="sm"
                        onClick={() => {
                          const nextGroups = groups.filter((x) => x.name !== g.name);
                          const nextAuto = routing.auto === g.name ? '' : routing.auto;
                          const removingReviews = reviews.account === g.name;
                          const removingOwn = reviews.own.account === g.name;
                          void onSave({
                            ...cfg,
                            routing: { ...routing, auto: nextAuto, groups: nextGroups },
                            projects: withGroupRenamed(cfg.projects, g.name, null),
                            reviews: {
                              ...reviews,
                              account: removingReviews ? '' : reviews.account,
                              model: removingReviews ? '' : reviews.model,
                              own: {
                                ...reviews.own,
                                account: removingOwn ? '' : reviews.own.account,
                                model: removingOwn ? '' : reviews.own.model,
                              },
                            },
                          });
                        }}
                      >
                        Remove
                      </Button>
                    </div>
                  </div>
                );
              })}
            </div>
          )}
          <div>
            <Button
              size="sm"
              icon="plus"
              onClick={() =>
                openDraft({
                  original: null,
                  name: '',
                  strategy: 'alternate-harness',
                  members: [],
                  useForAuto: groups.length === 0 && !routing.auto,
                  useForReviews: false,
                  useForOwnReviews: false,
                })
              }
            >
              Add routing group
            </Button>
          </div>
        </div>
        <label className="ca-field">
          <span>Jev routing instructions</span>
          <textarea
            rows={3}
            value={promptDraft}
            placeholder="Use Claude Opus for architecture and complex refactors; use Codex for quick fixes and tests."
            disabled={disabled}
            onChange={(e) => setPromptDraft(e.target.value)}
            onBlur={() => {
              if (promptDraft.trim() !== (routing.prompt ?? '').trim()) saveRouting({ ...routing, prompt: promptDraft.trim() });
            }}
          />
          <small>When Quick panel suggestions are on in Jev, Jev suggests which agent, model or routing group to start new work on in the quick panel based on what you type and these instructions.</small>
        </label>
      </fieldset>
      {draft && (
        <RoutingGroupDialog
          cfg={cfg}
          draft={draft}
          setDraft={setDraft}
          offered={offered}
          usage={usage}
          now={now}
          disabled={disabled}
          saving={saving}
          error={saveError}
          onClose={closeDraft}
          onSubmit={() => void submitGroup()}
        />
      )}
    </>
  );
}

