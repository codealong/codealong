// Settings › Boundaries (`[[boundaries]]`): disjoint sets of accounts whose sessions keep what
// they say among themselves, with per-boundary commercial-plan verification, decision model, and
// session emblem settings.

import { useState } from 'react';
import { emblemsLabel, outsideMembers } from '../../boundary';
import { choices, decisionsOf, forBoundary } from '../../decisions';
import { draws } from '../../harness';
import { PRIVACY_LEVELS, privacyLevelLabel } from '../../training';
import type { BoundaryCfg, Config, PrivacyLevel, Profile, SignIn } from '../../types';
import { Button, CheckBox, cx, Dialog } from '../primitives';
import { ProfileSelect } from '../ProfileSelect';
import type { PaneProps } from './shared';

interface BoundaryDraft {
  original: string | null;
  name: string;
  accounts: string[];
  require_commercial: boolean;
  /** Decision model name, '' for Jev (default), or 'none'. */
  decisions: string;
  /** Emblems policy: '' for auto inside boundary, an account name in `accounts`, 'emoji', or 'none'. */
  emblems: string;
  /** Optional privacy check level override: '' inherits `[privacy] level`. */
  privacy: '' | PrivacyLevel;
  /** Project names whose teams may receive this boundary's shared content. */
  share_teams: string[];
  /** Messages to sessions on your other machines are held for you, rather than turned down. */
  send_to_machines: boolean;
}

/** What's saved for `draft`. `was`, the boundary it edits, keeps what only config.toml sets
 *  (`session_link`). */
function draftToEntry(draft: BoundaryDraft, was?: BoundaryCfg): BoundaryCfg {
  const entry: BoundaryCfg = {
    ...was,
    name: draft.name.trim(),
    accounts: draft.accounts,
    require_commercial: draft.require_commercial,
    decisions: draft.decisions || undefined,
    emblems: draft.emblems || undefined,
  };
  if (draft.privacy) entry.privacy = draft.privacy;
  else delete entry.privacy;
  if (draft.share_teams.length > 0) entry.share_teams = draft.share_teams;
  else delete entry.share_teams;
  if (draft.send_to_machines) entry.send_to_machines = true;
  else delete entry.send_to_machines;
  return entry;
}

function privacyOptions(globalLevel: PrivacyLevel): Profile[] {
  return [
    { id: '', name: `Inherit default (${privacyLevelLabel(globalLevel)})` },
    ...PRIVACY_LEVELS.map((l) => ({ id: l.id, name: l.label })),
  ];
}

function emblemOptions(cfg: Config, accounts: string[]): Profile[] {
  const drawers = cfg.accounts.filter((a) => !a.disabled && draws(a.harness) && accounts.includes(a.name));
  return [
    { id: '', name: 'Auto (first drawing account in this boundary)' },
    ...drawers.map((a) => ({ id: a.name, name: `Draw with ${a.name}` })),
    { id: 'emoji', name: 'Emoji (via this boundary’s decision model)' },
    { id: 'none', name: 'None (no automatic emblems)' },
  ];
}

function BoundaryDialog({
  cfg,
  draft,
  setDraft,
  disabled,
  saving,
  error,
  onClose,
  onSubmit,
}: {
  cfg: Config;
  draft: BoundaryDraft;
  setDraft: React.Dispatch<React.SetStateAction<BoundaryDraft | null>>;
  disabled: boolean;
  saving: boolean;
  error: string | null;
  onClose: () => void;
  onSubmit: () => void;
}) {
  const locked = disabled || saving;
  const otherBoundaries = (cfg.boundaries ?? []).filter((b) => b.name !== draft.original);
  const ownerOf = (account: string) => otherBoundaries.find((b) => b.accounts.includes(account))?.name ?? null;
  const toggleAccount = (name: string, on: boolean) => {
    const accounts = on ? [...draft.accounts, name] : draft.accounts.filter((a) => a !== name);
    const keepEmblem = !draft.emblems || draft.emblems === 'emoji' || draft.emblems === 'none' || accounts.includes(draft.emblems);
    setDraft({ ...draft, accounts, emblems: keepEmblem ? draft.emblems : '' });
  };
  const toggleTeam = (project: string, on: boolean) => {
    const share_teams = on
      ? (draft.share_teams.includes(project) ? draft.share_teams : [...draft.share_teams, project])
      : draft.share_teams.filter((p) => p !== project);
    setDraft({ ...draft, share_teams });
  };
  const emblemProfiles = emblemOptions(cfg, draft.accounts);
  const emblemValue = emblemProfiles.some((p) => p.id === draft.emblems) ? draft.emblems : '';
  const globalPrivacy: PrivacyLevel = cfg.privacy?.level ?? 'private';
  const privacyProfiles = privacyOptions(globalPrivacy);
  const knownProjects = new Set(cfg.projects.map((p) => p.name));
  const unknownTeams = draft.share_teams.filter((p) => !knownProjects.has(p));
  return (
    <Dialog
      lifted
      className="ca-routingdlg"
      title={draft.original ? `Edit ${draft.original}` : 'New boundary'}
      busy={saving}
      onClose={onClose}
      onSubmit={onSubmit}
      foot={
        <>
          <Button variant="ghost" size="sm" onClick={onClose} disabled={saving}>
            Cancel
          </Button>
          <Button variant="primary" size="sm" type="submit" disabled={locked || !draft.name.trim() || draft.accounts.length === 0}>
            {draft.original ? 'Save boundary' : 'Add boundary'}
          </Button>
        </>
      }
    >
      <div className="ca-dialog-body ca-routingdlg-body">
        <fieldset className="ca-settings-fields" disabled={locked}>
          <label className="ca-field">
            <span>Name</span>
            <input
              value={draft.name}
              autoFocus={!draft.original}
              placeholder="authorized"
              spellCheck={false}
              autoCapitalize="off"
              autoCorrect="off"
              disabled={locked}
              onChange={(e) => setDraft({ ...draft, name: e.target.value })}
            />
            <small>
              Used by guard hooks (<code className="ca-ic">codealong account check --boundary</code>) and shown in boundary prompts.
            </small>
          </label>
          <div className="ca-field">
            <span>Accounts in this boundary</span>
            <small>Each account belongs to at most one boundary. Sessions on these accounts keep what they say among themselves.</small>
            {cfg.accounts.length === 0 ? (
              <p className="ca-empty">Add accounts in Settings › Accounts first.</p>
            ) : (
              cfg.accounts.map((a) => {
                const other = ownerOf(a.name);
                const checked = draft.accounts.includes(a.name);
                const unavailable = locked || !!other;
                return (
                  <label key={a.name} className={cx('ca-check', unavailable && 'is-disabled')}>
                    <CheckBox checked={checked} disabled={unavailable} onChange={(on) => toggleAccount(a.name, on)} />
                    <span>
                      {a.name}
                      {other ? ` (in ${other})` : a.disabled ? ' (turned off)' : ''}
                    </span>
                  </label>
                );
              })
            )}
          </div>
          <label className="ca-field ca-settings-check">
            <CheckBox checked={draft.require_commercial} disabled={locked} onChange={(on) => setDraft({ ...draft, require_commercial: on })} />
            <span>Require verified commercial plan</span>
            <small>
              Only accounts whose provider confirms a commercial plan (Claude Team/Enterprise, ChatGPT Business/Enterprise/Edu) qualify as inside. Turn off to isolate personal accounts or harnesses whose plans Codealong can’t verify.
            </small>
          </label>
          <label className="ca-field">
            <span>Decision model</span>
            <ProfileSelect value={draft.decisions || 'jev'} profiles={choices(decisionsOf(cfg), false)} onChange={(id) => setDraft({ ...draft, decisions: id === 'jev' ? '' : id })} />
            <small>The one model its sessions’ words may go to, whatever the default or their project says: Jev unless you pick another. Where their project chose another, they go to none.</small>
          </label>
          <label className="ca-field">
            <span>Session emblems</span>
            <ProfileSelect value={emblemValue} profiles={emblemProfiles} onChange={(emblems) => setDraft({ ...draft, emblems })} />
            <small>When Drawn emblems are on (Settings › Appearance), Auto picks a qualifying drawing account inside this boundary; or pin one here, switch this boundary to Emoji, or turn them off.</small>
          </label>
          <label className="ca-field">
            <span>Privacy checks</span>
            <ProfileSelect value={draft.privacy} profiles={privacyProfiles} onChange={(p) => setDraft({ ...draft, privacy: p as '' | PrivacyLevel })} />
            <small>Overrides the global privacy check level in Settings › Accounts for accounts in this boundary. Leave on Inherit to follow the global setting.</small>
          </label>
          <div className="ca-field">
            <span>Your other machines</span>
            <label className={cx('ca-check', locked && 'is-disabled')}>
              <CheckBox checked={draft.send_to_machines} disabled={locked} onChange={(on) => setDraft({ ...draft, send_to_machines: on })} />
              <span>Ask me to send its sessions’ messages there</span>
            </label>
            <small>You approve each message before it goes. Off, they’re turned down.</small>
          </div>
          {(cfg.projects.length > 0 || unknownTeams.length > 0) && (
            <div className="ca-field">
              <span>Share with project teams</span>
              <small>Allow this boundary’s sessions, dashboard sections, agent PR questions and shared bot memory to be shared with the selected projects’ teams. Its sessions go once Team settings › Sharing shares everything of protected accounts.</small>
              {cfg.projects.map((p) => (
                <label key={p.name} className={cx('ca-check', locked && 'is-disabled')}>
                  <CheckBox checked={draft.share_teams.includes(p.name)} disabled={locked} onChange={(on) => toggleTeam(p.name, on)} />
                  <span>{p.name}</span>
                </label>
              ))}
              {unknownTeams.map((name) => (
                <label key={name} className={cx('ca-check', locked && 'is-disabled')}>
                  <CheckBox checked disabled={locked} onChange={(on) => toggleTeam(name, on)} />
                  <span>{name} (not configured)</span>
                </label>
              ))}
            </div>
          )}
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

/** Settings › Boundaries (`[[boundaries]]`). */
export function BoundariesPane({
  cfg,
  disabled,
  onSave,
  signIns,
  saveError = null,
  onClearError,
}: PaneProps & { signIns: SignIn[]; saveError?: string | null; onClearError?: () => void }) {
  const boundaries: BoundaryCfg[] = cfg.boundaries ?? [];
  const [draft, setDraft] = useState<BoundaryDraft | null>(null);
  const [saving, setSaving] = useState(false);

  const openDraft = (next: BoundaryDraft) => {
    onClearError?.();
    setDraft(next);
  };
  const closeDraft = () => {
    onClearError?.();
    setDraft(null);
  };
  const submitBoundary = async () => {
    if (!draft || !draft.name.trim() || draft.accounts.length === 0 || saving) return;
    const entry = draftToEntry(draft, boundaries.find((b) => b.name === draft.original));
    const nextBoundaries = draft.original ? boundaries.map((b) => (b.name === draft.original ? entry : b)) : [...boundaries, entry];
    setSaving(true);
    const ok = await onSave({ ...cfg, boundaries: nextBoundaries });
    setSaving(false);
    if (ok) setDraft(null);
  };

  return (
    <>
      <div className="ca-settings-intro">
        <h3>Boundaries</h3>
        <p>
          Disjoint sets of accounts whose sessions keep what they say among themselves — prompts, replies, tool calls, and excerpts stay inside the boundary unless you let them out, and each boundary chooses which decision model and emblem drawer may read them.
        </p>
      </div>
      <fieldset className="ca-settings-fields" disabled={disabled}>
        <div className="ca-field">
          <span>Configured boundaries</span>
          {boundaries.length === 0 ? (
            <small>None configured yet. Add one to isolate work or sensitive accounts from personal ones.</small>
          ) : (
            <div className="ca-settings-cards">
              {boundaries.map((b) => (
                <div key={b.name} className="ca-ucard ca-acct">
                  <div className="ca-ucard-head">
                    <span className="ca-ucard-name">{b.name}</span>
                    <span className="ca-ucard-plan">{b.accounts.join(', ')}</span>
                    <span className="ca-tag">{b.require_commercial ? 'Commercial only' : 'Any plan'}</span>
                  </div>
                  <dl className="ca-kv">
                    <dt>Decisions</dt>
                    <dd>{forBoundary(b) ?? 'none'}</dd>
                    <dt>Emblems</dt>
                    <dd>{emblemsLabel(b)}</dd>
                    {b.privacy && (
                      <>
                        <dt>Privacy</dt>
                        <dd>{privacyLevelLabel(b.privacy)}</dd>
                      </>
                    )}
                    {!!b.share_teams?.length && (
                      <>
                        <dt>Team sharing</dt>
                        <dd>{b.share_teams.join(', ')}</dd>
                      </>
                    )}
                  </dl>
                  {outsideMembers(b, signIns).map((o) => (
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
                          original: b.name,
                          name: b.name,
                          accounts: [...b.accounts],
                          require_commercial: b.require_commercial,
                          decisions: b.decisions?.trim() ?? '',
                          emblems: b.emblems?.trim() ?? '',
                          privacy: b.privacy ?? '',
                          send_to_machines: !!b.send_to_machines,
                          share_teams: (b.share_teams ?? []).map((p) => p.trim()).filter(Boolean),
                        })
                      }
                    >
                      Edit
                    </Button>
                    <Button
                      variant="ghost"
                      size="sm"
                      onClick={() => void onSave({ ...cfg, boundaries: boundaries.filter((x) => x.name !== b.name) })}
                    >
                      Remove
                    </Button>
                  </div>
                </div>
              ))}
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
                  accounts: [],
                  require_commercial: true,
                  decisions: '',
                  emblems: '',
                  privacy: '',
                  send_to_machines: false,
                  share_teams: [],
                })
              }
            >
              Add boundary
            </Button>
          </div>
        </div>
      </fieldset>
      {draft && (
        <BoundaryDialog
          cfg={cfg}
          draft={draft}
          setDraft={setDraft}
          disabled={disabled}
          saving={saving}
          error={saveError}
          onClose={closeDraft}
          onSubmit={() => void submitBoundary()}
        />
      )}
    </>
  );
}
