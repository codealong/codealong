// Settings (⌘,): a form for everything in config.toml, in sections, and the file itself as a
// fallback. Form fields save as you leave them, each in its place in the file, so the file
// stays yours: comments and order included. Accounts keep their own add, edit and remove flow
// in AccountsSection. A search over the sections shows every section's settings that match
// (SettingsFind.tsx).

import { useCallback, useEffect, useRef, useState } from 'react';
import { getConfig, saveConfig } from '../api';
import { errorText } from '../report';
import type { AccountDefaults, BotItem, Config, ConfigView, DevicesView, Lane, Mcp, SignIn, TeamFile, Theme, Training, Usage } from '../types';
import { AccountsSection } from './AccountsSection';
import { AgentsSection } from './AgentsSection';
import { DecisionsPane } from './DecisionsPane';
import { DevicesPane } from './DevicesSection';
import { Button, cx, Dialog, Icon, NavItem } from './primitives';
import { SettingsFindField, useSettingsFind } from './SettingsFind';
import { AdvancedPane, ExperimentalPane, FilePane, type FileDraft } from './settings/AdvancedPanes';
import { AutomationPane } from './settings/AutomationPane';
import { BoundariesPane } from './settings/BoundariesPane';
import { AppearancePane, GeneralPane, QueuePane, SoundsPane } from './settings/GeneralPanes';
import { NEW_PROJECT, ProjectsPane } from './settings/ProjectsPane';
import { RoutingPane } from './settings/RoutingPane';

export { VOICE_DEFAULT } from './settings/AdvancedPanes';
export { EmblemsFields } from './settings/GeneralPanes';
export { NEW_PROJECT } from './settings/ProjectsPane';
export { movedMember } from './settings/RoutingPane';
export { ListField } from './settings/shared';

export type SettingsSection = 'general' | 'appearance' | 'queue' | 'sounds' | 'accounts' | 'boundaries' | 'routing' | 'automation' | 'agents' | 'devices' | 'projects' | 'jev' | 'advanced' | 'experimental' | 'file';

const SECTIONS: { id: SettingsSection; label: string; icon: string }[] = [
  { id: 'general', label: 'General', icon: 'settings' },
  { id: 'appearance', label: 'Appearance', icon: 'palette' },
  { id: 'queue', label: 'Queue', icon: 'inbox' },
  { id: 'sounds', label: 'Sounds', icon: 'bell' },
  { id: 'accounts', label: 'Accounts', icon: 'user' },
  { id: 'boundaries', label: 'Boundaries', icon: 'shield' },
  { id: 'routing', label: 'Routing', icon: 'git-fork' },
  { id: 'automation', label: 'Automation', icon: 'bolt' },
  { id: 'agents', label: 'Agents', icon: 'terminal' },
  { id: 'devices', label: 'Devices', icon: 'device-desktop' },
  { id: 'projects', label: 'Projects', icon: 'folder' },
  { id: 'jev', label: 'Decisions', icon: 'sparkles' },
  { id: 'advanced', label: 'Advanced', icon: 'gauge' },
  { id: 'experimental', label: 'Experimental', icon: 'flask' },
  { id: 'file', label: 'config.toml', icon: 'file' },
];


interface SettingsDialogProps {
  section: SettingsSection;
  onSection: (s: SettingsSection) => void;
  /** The account to scroll to, from a click on its usage chip; in Automation, the repo to show
   *  (`owner/name`), from a worktree's menu; in Projects, NEW_PROJECT opens a new project's form,
   *  from the project switcher's Add project…. */
  focus: string | null;
  usage: Usage[];
  /** Whether each account's provider may train on it (training.ts), for Accounts. */
  training?: Training[];
  /** The MCP servers each account's agents have (mcp.rs), for Accounts. */
  mcp?: Mcp[];
  /** Default mode, model, effort and start place per account (`account_defaults.rs`). */
  accountDefaults?: AccountDefaults[];
  /** Where each commercial boundary member's sign-in stands (signin.rs), for Boundaries. */
  signIns?: SignIn[];
  /** The terminal's and editor's names, for copy. */
  apps: { terminal: string; editor: string };
  theme: Theme;
  onPickTheme: (t: Theme) => void;
  now: number;
  onClose: () => void;
  /** Opens config.toml in the editor. */
  onOpenConfig: () => void;
  /** The board's worktrees, for Projects' reusable ones and the repos Automation can show. */
  lanes: Lane[];
  /** Reachable non-archived bots (local and online linked), for Projects' Default bot picker. */
  bots?: readonly BotItem[];
  /** Connected machines, for labeling linked bots in Projects' Default bot picker. */
  devices?: DevicesView | null;
  /** The repos' team files as read (teamfile.rs), for Automation. */
  teamFiles: TeamFile[];
}

export function SettingsDialog({ section, onSection, focus, usage, training, mcp, accountDefaults, signIns, apps, theme, onPickTheme, now, onClose, onOpenConfig, lanes, bots, devices, teamFiles }: SettingsDialogProps) {
  const [view, setView] = useState<ConfigView | null>(null);
  const [error, setError] = useState<string | null>(null);
  // What you've typed in the config.toml section, kept while you look at another section.
  const [fileDraft, setFileDraft] = useState<FileDraft | null>(null);
  // The search over the sections, and how many of each one's settings it finds once they're read.
  const [query, setQuery] = useState('');
  const [counts, setCounts] = useState<Record<string, number> | null>(null);
  const searching = query.trim() !== '';
  const findRef = useRef<HTMLInputElement>(null);
  const foundRef = useRef<HTMLDivElement>(null);
  useSettingsFind(foundRef, query, (next) => setCounts((was) => (was && JSON.stringify(was) === JSON.stringify(next) ? was : next)));
  useEffect(() => {
    if (!searching) setCounts(null);
  }, [searching]);
  /** A section, from the list or a section's name over what the search found: the search clears. */
  const open = (s: SettingsSection) => {
    setQuery('');
    onSection(s);
  };

  const load = useCallback(() => getConfig().then(setView).catch((e: unknown) => setError(errorText(e))), []);

  useEffect(() => {
    void load();
  }, [load]);

  // Edits made in the editor, or in another window, show up on focus.
  useEffect(() => {
    const onFocus = () => void load();
    window.addEventListener('focus', onFocus);
    return () => window.removeEventListener('focus', onFocus);
  }, [load]);

  /** Saves the whole config, then reads it back. Returns whether it saved. */
  const save = async (next: Config): Promise<boolean> => {
    setError(null);
    // Show the change at once; the file's own version replaces it after the save.
    setView((v) => (v ? { ...v, config: next } : v));
    try {
      await saveConfig(next);
      await load();
      return true;
    } catch (e) {
      setError(errorText(e));
      await load();
      return false;
    }
  };

  const cfg = view?.config ?? null;
  const broken = view?.error ?? null;

  const gate = broken && (searching || section !== 'file') && (
    <div className="ca-settings-broken" role="alert">
      <Icon name="alert" size={14} />
      <span>
        config.toml has an error, so these settings can't be changed here until it's fixed. <code className="ca-ic">{broken}</code>
      </span>
      <Button size="sm" onClick={() => open('file')}>
        Open config.toml
      </Button>
    </div>
  );

  // What Settings was opened for (an account to scroll to, a repo for Automation, a new project's
  // form) is the section's own: what the search finds is as it goes everywhere, its repo picker out
  // of sight, and nothing in it takes the keyboard from the search.
  const aim = searching ? null : focus;
  const paneOf = (s: SettingsSection): React.ReactNode => {
    if (s === 'accounts')
      return (
        <AccountsSection
          focus={aim}
          usage={usage}
          training={training}
          mcp={mcp}
          accountDefaults={accountDefaults}
          terminal={apps.terminal}
          editor={apps.editor}
          cfg={cfg}
          cfgDisabled={!!broken}
          now={now}
          onSaved={() => void load()}
        />
      );
    if (s === 'agents') return <AgentsSection cfg={cfg} disabled={!!broken} onSave={save} />;
    if (view === null) return error ? <p className="ca-form-error">{error}</p> : <p className="ca-empty">Reading settings…</p>;
    if (s === 'file') return <FilePane view={view} draft={fileDraft} onDraft={setFileDraft} editor={apps.editor} onOpenConfig={onOpenConfig} onSaved={() => void load()} />;
    if (!cfg) return null;
    switch (s) {
      case 'general':
        return <GeneralPane cfg={cfg} view={view} disabled={!!broken} onSave={save} now={now} />;
      case 'appearance':
        return <AppearancePane cfg={cfg} theme={theme} onPickTheme={onPickTheme} disabled={!!broken} onSave={save} />;
      case 'queue':
        return <QueuePane cfg={cfg} disabled={!!broken} onSave={save} moves={!searching} />;
      case 'sounds':
        return <SoundsPane cfg={cfg} names={view.sounds ?? []} disabled={!!broken} onSave={save} onError={setError} />;
      case 'boundaries':
        return <BoundariesPane cfg={cfg} disabled={!!broken} onSave={save} signIns={signIns ?? []} saveError={error} onClearError={() => setError(null)} />;
      case 'routing':
        return <RoutingPane cfg={cfg} disabled={!!broken} onSave={save} usage={usage} now={now} saveError={error} onClearError={() => setError(null)} />;
      case 'automation':
        return <AutomationPane cfg={cfg} disabled={!!broken} onSave={save} onReload={() => void load()} defaultPrompt={view.reviewPrompt ?? ''} usage={usage} now={now} lanes={lanes} teamFiles={teamFiles} focus={aim} />;
      case 'devices':
        return <DevicesPane cfg={cfg} disabled={!!broken} onSave={save} now={now} />;
      case 'projects':
        return <ProjectsPane cfg={cfg} chromeProfiles={view.chromeProfiles ?? []} disabled={!!broken} onSave={save} lanes={lanes} bots={bots} devices={devices} adding={aim === NEW_PROJECT} />;
      case 'jev':
        return <DecisionsPane cfg={cfg} disabled={!!broken} onSave={(next) => void save(next)} />;
      case 'advanced':
        return <AdvancedPane cfg={cfg} view={view} disabled={!!broken} onSave={save} />;
      case 'experimental':
        return <ExperimentalPane cfg={cfg} view={view} disabled={!!broken} onSave={save} />;
    }
  };

  // While searching, every section but the file itself, each under its name, narrowed to what
  // matches (SettingsFind.tsx); the file has no settings to narrow to.
  const found = SECTIONS.filter((s) => s.id !== 'file');
  const nothing = counts !== null && found.every((s) => !counts[s.id]);

  return (
    <Dialog
      className="ca-settings"
      title="Settings"
      onClose={onClose}
      aside={
        <span className="ca-settings-path" title={view?.path}>
          {view?.path ?? ''}
        </span>
      }
      foot={
        <Button variant="primary" size="sm" onClick={onClose}>
          Done
        </Button>
      }
    >
      <div className="ca-settings-body">
        <nav className="ca-settings-nav" aria-label="Settings sections">
          <SettingsFindField inputRef={findRef} value={query} onChange={setQuery} autoFocus={focus === null} />
          {SECTIONS.map((s) => {
            // While searching: how many settings each section has that match, the ones with none
            // faded. The file isn't searched, and is where to look for what the form doesn't have.
            const n = searching && counts && s.id !== 'file' ? (counts[s.id] ?? 0) : null;
            return <NavItem key={s.id} label={s.label} icon={s.icon} active={!searching && section === s.id} count={n || undefined} className={cx(n === 0 && 'is-unmatched')} onClick={() => open(s.id)} />;
          })}
        </nav>
        {searching ? (
          <div ref={foundRef} className="ca-settings-pane ca-settings-found">
            {gate}
            {found.map((s) => (
              <section key={s.id} className="ca-settings-found-section" data-section={s.id} data-label={s.label} aria-label={s.label}>
                <button type="button" className="ca-settings-found-head" title={`Open ${s.label}`} onClick={() => open(s.id)}>
                  <Icon name={s.icon} size={14} />
                  <span>{s.label}</span>
                  <Icon name="chevron-right" size={12} />
                </button>
                <div className="ca-settings-found-pane" data-pane>
                  {paneOf(s.id)}
                </div>
              </section>
            ))}
            {nothing && (
              <div className="ca-settings-found-none">
                <p>No settings match “{query.trim()}”.</p>
                <p>
                  config.toml has a few the form doesn’t.{' '}
                  <button type="button" className="ca-linkbtn" onClick={() => open('file')}>
                    Open config.toml
                  </button>
                </p>
              </div>
            )}
          </div>
        ) : (
          <div className={section === 'file' ? 'ca-settings-pane is-file' : 'ca-settings-pane'}>
            {gate}
            {paneOf(section)}
          </div>
        )}
      </div>
      {error && view !== null && (searching || (section !== 'accounts' && section !== 'agents')) && (
        <p className="ca-settings-error ca-form-error" role="alert">
          {error}
        </p>
      )}
    </Dialog>
  );
}
