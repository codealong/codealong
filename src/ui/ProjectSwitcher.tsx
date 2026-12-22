// The app-wide project switcher, top left, like an account or org switcher.

import { useRef, useState } from 'react';
import type { LogoStatus, ProjectSummary } from '../types';
import { cx, Icon, Mark, StatusGlyph } from './primitives';
import { ProjectIcon } from './ProjectSaid';
import { useDismiss } from './useDismiss';
import { LOGO_LABEL } from '../logo';
import { keysIn, keysSaid } from '../platform';

import { ALL_PROJECTS } from '../quick';
export { ALL_PROJECTS };

/** ⌥⌘1 to ⌥⌘9 pick the menu's first nine projects and ⌥⌘0 all of them. Plain ⌘ digits open the
 * selected worktree, and ⌘⇧3 to ⌘⇧5 are macOS's screenshots. */
export function projectForDigit(digit: number, projects: ProjectSummary[]): string | undefined {
  if (digit === 0) return ALL_PROJECTS;
  return projects[digit - 1]?.name;
}

export function projectKey(name: string, projects: ProjectSummary[]): string | null {
  if (name === ALL_PROJECTS) return keysSaid('⌥⌘0');
  const i = projects.findIndex((p) => p.name === name);
  return i >= 0 && i < 9 ? keysSaid(`⌥⌘${i + 1}`) : null;
}

/** What waits for you in a project: agents and PRs that need you, agents that finished. */
export interface ActionCounts {
  needs: number;
  unread: number;
}

interface ProjectSwitcherProps {
  logoStatus: LogoStatus;
  projects: ProjectSummary[];
  current: string;
  total: number;
  actions: Record<string, ActionCounts>;
  onPick: (name: string) => void;
  /** Opens a project in a window of its own. */
  onOpenWindow: (name: string) => void;
  /** Opens Settings › Projects with a new project's form. */
  onAddProject: () => void;
  onEditProjects: () => void;
}

export function ProjectSwitcher({ logoStatus, projects, current, total, actions, onPick, onOpenWindow, onAddProject, onEditProjects }: ProjectSwitcherProps) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useDismiss(ref, () => setOpen(false), { when: open });
  const pick = (name: string) => {
    setOpen(false);
    onPick(name);
  };
  // Other projects' action items badge the button, so nothing waits unseen behind the switcher.
  const others = projects.filter((p) => p.name !== current && current !== ALL_PROJECTS);
  const otherNeeds = others.reduce((n, p) => n + (actions[p.name]?.needs ?? 0), 0);
  const otherUnread = others.reduce((n, p) => n + (actions[p.name]?.unread ?? 0), 0);
  const badgeTitle = otherNeeds > 0 ? `${otherNeeds} in other projects need you` : otherUnread > 0 ? `${otherUnread} finished in other projects` : '';
  const item = (name: string, count: number, icon?: ProjectSummary['icon']) => {
    const a = actions[name];
    const key = projectKey(name, projects);
    return (
      <div key={name} className="ca-projswitch-row" role="none">
        <button type="button" role="menuitemradio" aria-checked={name === current} className={cx('ca-menu-item', name === current && 'is-on')} onClick={() => pick(name)}>
          {name === ALL_PROJECTS ? <Icon name="stack" size={16} /> : <ProjectIcon src={icon} size={16} fallback />}
          <span className="ca-menu-label">
            <span>{name}</span>
          </span>
          {a && a.needs > 0 && (
            <span className="ca-projswitch-action is-needs" title={`${a.needs} need you`}>
              <StatusGlyph status="needs" size={10} title="" />
              {a.needs}
            </span>
          )}
          {a && a.unread > 0 && (
            <span className="ca-projswitch-action is-unread" title={`${a.unread} finished`}>
              <StatusGlyph status="unread" size={10} title="" />
              {a.unread}
            </span>
          )}
          <span className="ca-nav-count" title={`${count} worktrees`}>
            {count}
          </span>
          <span className="ca-projswitch-key">{key}</span>
          <span className="ca-projswitch-check">{name === current ? <Icon name="check" size={14} /> : null}</span>
        </button>
        <button
          type="button"
          role="menuitem"
          className="ca-projswitch-newwin"
          aria-label={`Open ${name} in a new window`}
          title={keysIn(name === current ? 'Open in a new window (⌘⇧N)' : 'Open in a new window')}
          onClick={() => {
            setOpen(false);
            onOpenWindow(name);
          }}
        >
          <Icon name="external" size={14} />
        </button>
      </div>
    );
  };
  const currentIcon = current === ALL_PROJECTS ? null : projects.find((p) => p.name === current)?.icon;
  return (
    <div className="ca-projswitch" ref={ref}>
      <button
        type="button"
        className="ca-projswitch-btn"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-label={`${current}. Switch project${badgeTitle ? `. ${badgeTitle}` : ''}. Codealong: ${LOGO_LABEL[logoStatus]}`}
        title={keysIn(`Switch project (⌘P)${badgeTitle ? `. ${badgeTitle}.` : ''} · Codealong: ${LOGO_LABEL[logoStatus]}`)}
        onClick={() => setOpen(!open)}
      >
        <ProjectIcon src={currentIcon} size={16} fallback={<Mark size={16} status={logoStatus} />} />
        <span className="ca-projswitch-name">{current}</span>
        {otherNeeds > 0 ? <span className="ca-projswitch-badge">{otherNeeds}</span> : otherUnread > 0 ? <span className="ca-projswitch-dot" /> : null}
        <Icon name="chevron-down" size={12} />
      </button>
      {open && (
        <div className="ca-menu ca-projswitch-menu" role="menu">
          {projects.map((p) => item(p.name, p.lanes, p.icon))}
          <div className="ca-menu-sep" role="separator" />
          {item(ALL_PROJECTS, total)}
          <div className="ca-menu-sep" role="separator" />
          <button
            type="button"
            role="menuitem"
            className="ca-menu-item"
            onClick={() => {
              setOpen(false);
              onAddProject();
            }}
          >
            <Icon name="plus" size={16} />
            <span className="ca-menu-label">
              <span>Add project…</span>
            </span>
          </button>
          <button
            type="button"
            role="menuitem"
            className="ca-menu-item"
            onClick={() => {
              setOpen(false);
              onEditProjects();
            }}
          >
            <Icon name="settings" size={16} />
            <span className="ca-menu-label">
              <span>Edit projects…</span>
            </span>
          </button>
        </div>
      )}
    </div>
  );
}

/** Opens the switcher from anywhere: exposed so ⌘P can click it. */
export function openSwitcher() {
  document.querySelector<HTMLButtonElement>('.ca-projswitch-btn')?.click();
}
