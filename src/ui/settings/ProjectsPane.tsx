// Projects pane: project definitions, repo/folder globs, Chrome profiles, and reusable worktrees.

import { useContext, useRef, useState } from 'react';
import { saveProjectPicture, setReusable } from '../../api';
import { withProjectRenamed } from '../../boundary';
import { choices, decisionsOf, forProject } from '../../decisions';
import { worktreeName } from '../../lanes';
import { keysIn, platform } from '../../platform';
import { REUSE_STATE, REUSE_WORDS } from '../../reusable';
import { errorText } from '../../report';
import { defaultBotName, defaultBotProfiles } from '../../quickBots';
import type { ArchiveTargetCfg, BotItem, ChromeProfile, DevicesView, Lane, Profile, ProjectArchiveCfg, ProjectCfg, RoutingGroupCfg } from '../../types';
import { browserProfileLabel, ChromeProfileSelect } from '../PreviewBits';
import { Button, CheckBox } from '../primitives';
import { ProjectIcon, ProjectIcons } from '../ProjectSaid';
import { TeamSettingsButton } from '../ProjectTeam';
import { ProfileSelect } from '../ProfileSelect';
import { ListField, type PaneProps } from './shared';

/* ---- Projects ---- */

/** Settings' `focus` in Projects that opens a new project's form. */
export const NEW_PROJECT = 'new';

export interface ProjectDraft {
  /** The project being edited, or null when adding one. */
  original: string | null;
  name: string;
  icon?: ProjectCfg['icon'];
  repos: string[];
  folders: string[];
  /** '' opens its previews in the default browser. */
  chromeProfile: string;
  /** The routing group Auto starts from here; '' for Routing's. */
  group: string;
  /** Bare id of the default coordinator bot for this project; '' for none. */
  defaultBot: string;
  /** Extra routing instructions for the decision model in the quick panel; '' for none. */
  routingPrompt: string;
  /** The decision model that may read it; '' for the default. */
  decisions: string;
  /** The transcript archive target name; '' to keep sessions local-only. */
  archiveTarget: string;
}

const NO_DRAFT: ProjectDraft = { original: null, name: '', repos: [], folders: [], chromeProfile: '', group: '', defaultBot: '', routingPrompt: '', decisions: '', archiveTarget: '' };

/** The project the form saves: what it edits, and what it doesn't show kept from the project it
 * edits (`was`), such as the environment its sessions take (`env`, set in config.toml) and any
 * per-project archive filters. */
export function projectOf(draft: ProjectDraft, was: ProjectCfg | undefined): ProjectCfg {
  const archiveTarget = draft.archiveTarget.trim();
  const archive: ProjectArchiveCfg | undefined = archiveTarget ? { ...(was?.archive ?? {}), target: archiveTarget } : undefined;
  return {
    name: draft.name.trim(),
    ...(draft.icon ? { icon: draft.icon } : {}),
    repos: draft.repos,
    folders: draft.folders,
    ...(draft.chromeProfile.trim() ? { chrome_profile: draft.chromeProfile.trim() } : {}),
    ...(draft.group ? { default: draft.group } : {}),
    ...(draft.defaultBot.trim() ? { default_bot: draft.defaultBot.trim() } : {}),
    ...(draft.routingPrompt.trim() ? { routing_prompt: draft.routingPrompt.trim() } : {}),
    ...(draft.decisions ? { decisions: draft.decisions } : {}),
    ...(was?.env && Object.keys(was.env).length > 0 ? { env: was.env } : {}),
    ...(archive ? { archive } : {}),
  };
}

function archiveTargetProfiles(targets: ArchiveTargetCfg[], selected: string): Profile[] {
  const list: Profile[] = [
    { id: '', name: 'Off (local only)' },
    ...targets.map((t) => ({ id: t.name, name: `${t.name} (${t.provider}: ${t.bucket})` })),
  ];
  if (selected && !targets.some((t) => t.name === selected)) {
    list.push({ id: selected, name: `${selected} (not configured)` });
  }
  return list;
}

function draftOf(p: ProjectCfg): ProjectDraft {
  return {
    original: p.name,
    name: p.name,
    icon: p.icon,
    repos: p.repos,
    folders: p.folders,
    chromeProfile: p.chrome_profile ?? '',
    group: p.default?.trim() ?? '',
    defaultBot: p.default_bot?.trim() ?? '',
    routingPrompt: p.routing_prompt ?? '',
    decisions: p.decisions?.trim() ?? '',
    archiveTarget: p.archive?.target?.trim() ?? '',
  };
}

function ProjectCard({
  project: p,
  cfg,
  chromeProfiles,
  bots,
  devices,
  removing,
  busy,
  onEdit,
  onAskRemove,
  onCancelRemove,
  onRemove,
}: {
  project: ProjectCfg;
  cfg: PaneProps['cfg'];
  chromeProfiles: ChromeProfile[];
  bots: readonly BotItem[];
  devices?: DevicesView | null;
  removing: boolean;
  busy: boolean;
  onEdit: () => void;
  onAskRemove: () => void;
  onCancelRemove: () => void;
  onRemove: () => void;
}) {
  const defaultBotLabel = defaultBotName(p.default_bot, bots, devices);
  return (
    <div className="ca-ucard ca-acct">
      <div className="ca-ucard-head">
        {p.icon && <ProjectIcon src={p.icon} size={16} fallback />}
        <span className="ca-ucard-name">{p.name}</span>
        <TeamSettingsButton project={p.name} />
      </div>
      <dl className="ca-kv">
        <dt>Repos</dt>
        <dd className="ca-code">{p.repos.length ? p.repos.join(', ') : 'None'}</dd>
        <dt>Folders</dt>
        <dd className="ca-code">{p.folders.length ? p.folders.join(', ') : 'None'}</dd>
        {p.chrome_profile && (
          <>
            <dt>Previews</dt>
            <dd>{browserProfileLabel(p.chrome_profile, chromeProfiles)}</dd>
          </>
        )}
        {p.default && (
          <>
            <dt>Auto</dt>
            <dd>Group: {p.default}</dd>
          </>
        )}
        {defaultBotLabel && (
          <>
            <dt>Default bot</dt>
            <dd>{defaultBotLabel}</dd>
          </>
        )}
        {p.routing_prompt && (
          <>
            <dt>Routing</dt>
            <dd>{p.routing_prompt}</dd>
          </>
        )}
        {p.decisions && (
          <>
            <dt>Decisions</dt>
            <dd>{forProject(decisionsOf(cfg), p) ?? 'None'}</dd>
          </>
        )}
        {p.archive?.target && (
          <>
            <dt>Archive</dt>
            <dd>
              {p.archive.target}
              {p.archive.include_boundary ? ' (includes boundary accounts)' : ''}
            </dd>
          </>
        )}
      </dl>
      {removing ? (
        <div className="ca-acct-confirm" role="alert">
          <span>
            Remove <strong>{p.name}</strong>? Its repos move to Elsewhere. Nothing is deleted from disk.
          </span>
          <Button size="sm" disabled={busy} onClick={onRemove}>
            Remove
          </Button>
          <Button variant="ghost" size="sm" onClick={onCancelRemove}>
            Cancel
          </Button>
        </div>
      ) : (
        <div className="ca-acct-actions">
          <Button variant="ghost" size="sm" onClick={onEdit}>
            Edit
          </Button>
          <Button variant="ghost" size="sm" onClick={onAskRemove}>
            Remove
          </Button>
        </div>
      )}
    </div>
  );
}

/** The groups a project's Auto can start from, after Routing's own (''), which says what that is. */
function projectGroupProfiles(groups: RoutingGroupCfg[], auto: string): Profile[] {
  return [{ id: '', name: auto ? `As Routing says (group: ${auto})` : 'As Routing says' }, ...groups.map((g) => ({ id: g.name, name: `Group: ${g.name}` }))];
}

/** Keep the picture in the draft until Save, like the other project fields. */
function IconField({ name, icon, busy, onPick }: { name: string; icon: ProjectCfg['icon']; busy: boolean; onPick: (file: File | null) => void }) {
  const input = useRef<HTMLInputElement>(null);
  const automatic = useContext(ProjectIcons).get(name);
  return (
    <div className="ca-field">
      <span>Project icon</span>
      <div className="ca-acct-actions">
        <ProjectIcon src={icon ?? (typeof automatic === 'string' ? automatic : null)} size={24} fallback />
        <input
          ref={input}
          type="file"
          hidden
          accept={platform() === 'mac' ? 'image/png,image/jpeg,image/webp,image/gif' : 'image/png'}
          onChange={(e) => {
            const file = e.target.files?.[0];
            e.target.value = '';
            if (file) onPick(file);
          }}
        />
        <Button size="sm" disabled={busy} onClick={() => input.current?.click()}>{icon ? 'Change image…' : 'Choose image…'}</Button>
        {icon && <Button size="sm" variant="ghost" disabled={busy} onClick={() => onPick(null)}>Use default</Button>}
      </div>
      {!icon && <small>Defaults to the GitHub organization’s avatar when available.</small>}
    </div>
  );
}

export function ProjectsPane({ cfg, chromeProfiles, disabled, onSave, lanes, bots = [], devices, adding }: PaneProps & { chromeProfiles: ChromeProfile[]; lanes: Lane[]; bots?: readonly BotItem[]; devices?: DevicesView | null; adding: boolean }) {
  const groups = cfg.routing?.groups ?? [];
  const archiveTargets = cfg.transcript_archive?.targets ?? [];
  const [draft, setDraft] = useState<ProjectDraft | null>(adding ? NO_DRAFT : null);
  const [removing, setRemoving] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const [pictureError, setPictureError] = useState<string | null>(null);
  const pick = async (file: File | null) => {
    setPictureError(null);
    setBusy(true);
    try {
      const icon = file ? { picture: await saveProjectPicture(file), monochrome: false } : null;
      setDraft((current) => current && { ...current, icon });
    } catch (e) {
      setPictureError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const commit = async (projects: ProjectCfg[], boundaries = cfg.boundaries) => {
    setBusy(true);
    const ok = await onSave(boundaries === cfg.boundaries ? { ...cfg, projects } : { ...cfg, projects, boundaries });
    setBusy(false);
    return ok;
  };

  const submit = async () => {
    if (!draft || busy) return;
    const entry = projectOf(draft, cfg.projects.find((p) => p.name === draft.original));
    const next = draft.original ? cfg.projects.map((p) => (p.name === draft.original ? entry : p)) : [...cfg.projects, entry];
    const boundaries = draft.original && draft.original !== entry.name && cfg.boundaries
      ? withProjectRenamed(cfg.boundaries, draft.original, entry.name)
      : cfg.boundaries;
    if (await commit(next, boundaries)) setDraft(null);
  };

  const remove = async (name: string) => {
    const boundaries = cfg.boundaries ? withProjectRenamed(cfg.boundaries, name, null) : cfg.boundaries;
    if (await commit(cfg.projects.filter((p) => p.name !== name), boundaries)) setRemoving(null);
  };

  const form = draft && (
    <form
      className="ca-ucard ca-acct-form"
      onSubmit={(e) => {
        e.preventDefault();
        void submit();
      }}
    >
      <div className="ca-acct-form-head">
        <span className="ca-ucard-name">{draft.original ? `Edit ${draft.original}` : 'New project'}</span>
      </div>
      <label className="ca-field">
        <span>Name</span>
        <input value={draft.name} autoFocus spellCheck={false} autoCorrect="off" onChange={(e) => setDraft({ ...draft, name: e.target.value })} />
        <small>What the project switcher shows.</small>
      </label>
      <IconField name={draft.original ?? ''} icon={draft.icon} busy={busy} onPick={pick} />
      {pictureError && <p className="ca-form-error" role="alert">{pictureError}</p>}
      {draft.icon && (
        <label className="ca-field ca-settings-check">
          <CheckBox checked={draft.icon.monochrome} onChange={(monochrome) => setDraft({ ...draft, icon: { ...draft.icon!, monochrome } })} />
          <span>Use text color</span>
          <small>For logos with a transparent background. The mark follows the text in light and dark mode.</small>
        </label>
      )}
      <div className="ca-field">
        <span>Repos</span>
        <ListField items={draft.repos} placeholder="github.com/owner/*" addLabel="Add repo" onChange={(repos) => setDraft({ ...draft, repos })} />
        <small>
          <code className="ca-ic">github.com/owner/*</code> for every repo of an owner, or <code className="ca-ic">github.com/owner/name</code> for one.
        </small>
      </div>
      <div className="ca-field">
        <span>Folders</span>
        <ListField items={draft.folders} placeholder="~/projects/notes" addLabel="Add folder" onChange={(folders) => setDraft({ ...draft, folders })} />
        <small>Other folders that belong to the project. A repo here is this project’s, whatever its remote matches.</small>
      </div>
      {(chromeProfiles.length > 0 || draft.chromeProfile) && (
        <label className="ca-field">
          <span>Browser profile</span>
          <ChromeProfileSelect value={draft.chromeProfile} profiles={chromeProfiles} none="None: the default browser" onChange={(chromeProfile) => setDraft({ ...draft, chromeProfile })} />
          <small>Its worktrees’ previews, and links to them in conversations, open in this profile, with its sign-in and cookies. A worktree can pick its own in its Preview URL sheet.</small>
        </label>
      )}
      {(groups.length > 0 || draft.group) && (
        <label className="ca-field">
          <span>Auto starts on</span>
          <ProfileSelect value={draft.group} profiles={projectGroupProfiles(groups, cfg.routing?.auto ?? '')} onChange={(group) => setDraft({ ...draft, group })} />
          <small>The routing group a session started here on Auto goes on, from the quick panel, codealong start, a schedule, a review or a meeting, in place of the one Routing sets. Picking an account or a group yourself still goes where you pick.</small>
        </label>
      )}
      {(bots.length > 0 || draft.defaultBot) && (
        <label className="ca-field">
          <span>Default bot</span>
          <ProfileSelect value={draft.defaultBot} profiles={defaultBotProfiles(bots, devices, draft.defaultBot)} onChange={(defaultBot) => setDraft({ ...draft, defaultBot })} />
          <small>{keysIn('The bot prompts in this project hand off to first in the quick panel (⏎) without waiting for suggestions, and where Improve Codealong sends requests. Stored by bot id so moving the bot to another Mac keeps working.')}</small>
        </label>
      )}
      <label className="ca-field">
        <span>Routing instructions</span>
        <textarea
          rows={3}
          value={draft.routingPrompt}
          placeholder="Use the authorized group if the prompt mentions production or customer data."
          onChange={(e) => setDraft({ ...draft, routingPrompt: e.target.value })}
        />
        <small>When Quick panel suggestions are on, tells the decision model when to pick a specific agent, model or routing group for new work in this project. Combined with Settings › Routing’s instructions; when no rule applies, Auto keeps its normal rule.</small>
      </label>
      <label className="ca-field">
        <span>Decision model</span>
        <ProfileSelect value={draft.decisions} profiles={choices(decisionsOf(cfg), true)} onChange={(decisions) => setDraft({ ...draft, decisions })} />
        <small>The one model what’s said here may go to, for the quick panel, session status, todos and pull requests (Settings › Decisions): its sessions’ words go nowhere else, and to none with None. A session in a boundary goes by its boundary’s, and to none when the two differ.</small>
      </label>
      {(archiveTargets.length > 0 || draft.archiveTarget) && (
        <label className="ca-field">
          <span>Transcript archive</span>
          <ProfileSelect value={draft.archiveTarget} profiles={archiveTargetProfiles(archiveTargets, draft.archiveTarget)} onChange={(archiveTarget) => setDraft({ ...draft, archiveTarget })} />
          <small>
            Archive scrubbed session transcripts and git diffs to a bucket or folder configured under <code className="ca-ic">[transcript_archive]</code> in config.toml. Accounts in a boundary stay local unless <code className="ca-ic">include_boundary = true</code> is set.
            {!draft.archiveTarget && draft.original && cfg.projects.find((p) => p.name === draft.original)?.archive && (
              <> Saving with Off also removes this project’s archive filters and redaction overrides from config.toml.</>
            )}
          </small>
        </label>
      )}
      <div className="ca-acct-actions">
        <Button variant="primary" size="sm" type="submit" disabled={busy || !draft.name.trim()}>
          {draft.original ? 'Save' : 'Add project'}
        </Button>
        <Button variant="ghost" size="sm" disabled={busy} onClick={() => { setDraft(null); setPictureError(null); }}>
          Cancel
        </Button>
      </div>
    </form>
  );

  return (
    <>
      <div className="ca-settings-intro">
        <h3>Projects</h3>
        <p>A project groups repos by pattern, plus any plain folders. Repos no project claims show under Elsewhere.</p>
      </div>
      <fieldset className="ca-settings-cards" disabled={disabled || busy}>
        {cfg.projects.map((p) =>
          draft?.original === p.name ? (
            <div key={p.name}>{form}</div>
          ) : (
            <ProjectCard
              key={p.name}
              project={p}
              cfg={cfg}
              chromeProfiles={chromeProfiles}
              bots={bots}
              devices={devices}
              removing={removing === p.name}
              busy={busy}
              onEdit={() => {
                setRemoving(null);
                setPictureError(null);
                setDraft(draftOf(p));
              }}
              onAskRemove={() => setRemoving(p.name)}
              onCancelRemove={() => setRemoving(null)}
              onRemove={() => void remove(p.name)}
            />
          ),
        )}
        {cfg.projects.length === 0 && !draft && <p className="ca-empty">No projects yet. Everything shows under Elsewhere until you add one.</p>}
        {draft && !draft.original && form}
        {!draft && (
          <div className="ca-acct-add">
            <Button
              icon="plus"
              onClick={() => {
                setRemoving(null);
                setDraft(NO_DRAFT);
              }}
            >
              Add project
            </Button>
          </div>
        )}
      </fieldset>
      <ReusableWorktrees lanes={lanes} />
    </>
  );
}


/**
 * Worktrees that take one piece of work after another, by project, and ones whose branch has
 * carried several merged PRs as a reused worktree's does (board::looks_reusable), to make
 * reusable with a click. Marks are kept in worktrees.json, not config.toml (reusable.rs), and a
 * worktree's menu changes them too.
 */
function ReusableWorktrees({ lanes }: { lanes: Lane[] }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const mine = lanes.filter((l) => !l.device && l.project !== 'Elsewhere');
  const suggested = mine.filter((l) => l.looksReusable);
  const byProject = new Map<string, Lane[]>();
  for (const l of mine) if (l.reuse) byProject.set(l.project, [...(byProject.get(l.project) ?? []), l]);
  const mark = async (l: Lane, on: boolean) => {
    setBusy(true);
    setError(null);
    try {
      await setReusable(l.id, on);
    } catch (e) {
      setError(errorText(e));
    }
    setBusy(false);
  };
  const name = (l: Lane) => `${l.repo} · ${worktreeName(l)}`;
  // Why one is reusable: a main worktree is unless marked otherwise (board::reusable); the rest
  // were marked.
  const why = (l: Lane) => (l.origin === 'main' ? 'main worktree' : 'marked');
  return (
    <>
      <div className="ca-settings-intro">
        <h3>Reusable worktrees</h3>
        <p>
          A reusable worktree takes one piece of work after another; the rest are kept for one piece of work each. New work in a repo starts in its reusable worktrees, the ones free of work first.
          Main worktrees are reusable unless you turn them off; a worktree's right-click menu has Reuse for new work.
        </p>
      </div>
      <div className="ca-settings-cards">
        {error && (
          <p className="ca-acct-note" role="alert">
            {error}
          </p>
        )}
        {suggested.length > 0 && (
          <div className="ca-ucard ca-acct">
            <div className="ca-ucard-head">
              <span className="ca-ucard-name">These look reusable</span>
            </div>
            <p className="ca-acct-note">Their branches have carried several merged PRs, one after another.</p>
            {suggested.map((l) => (
              <div key={l.id} className="ca-reuse-row">
                <span className="ca-code" title={l.path}>
                  {name(l)}
                </span>
                <span className="ca-acct-actions">
                  <Button size="sm" disabled={busy} onClick={() => void mark(l, true)}>
                    Reuse for new work
                  </Button>
                  <Button variant="ghost" size="sm" disabled={busy} onClick={() => void mark(l, false)}>
                    Not this one
                  </Button>
                </span>
              </div>
            ))}
          </div>
        )}
        {[...byProject].map(([project, list]) => (
          <div key={project} className="ca-ucard ca-acct">
            <div className="ca-ucard-head">
              <span className="ca-ucard-name">{project}</span>
            </div>
            {list.map((l) => (
              <div key={l.id} className="ca-reuse-row">
                <span className="ca-code" title={l.path}>
                  {name(l)}
                </span>
                <span className="ca-meta" title={l.reuse ? REUSE_WORDS[l.reuse] : undefined}>
                  {l.reuse ? `${REUSE_STATE[l.reuse]} · ${why(l)}` : ''}
                </span>
              </div>
            ))}
          </div>
        ))}
        {byProject.size === 0 && suggested.length === 0 && <p className="ca-empty">No reusable worktrees yet.</p>}
      </div>
    </>
  );
}

