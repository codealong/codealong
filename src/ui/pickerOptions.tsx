// Repos, worktrees and sessions as a picker's options (Picker.tsx), wherever one is picked: the
// quick panel's menu of where a session starts, and the schedule dialog's worktree and session
// fields. A worktree reads by name and branch with its status; a session by its title, where it
// works and its account (said last), with its status and how long since it last did anything. The
// schedule dialog lists worktrees in laneGroups' order, the seldom picked folded away; the quick
// panel lists repos (quick.ts `repoChoices`), each with its worktrees inside it (`repoWorktrees`).
// Its menu also takes a folder's path, new or not on the board, as folderChoices offers it.
// The panel's project, type and machine menus are here too (`projectMenu`, `typesMenu`, `machineMenu`).

import { ago } from '../format';
import { laneWaits } from '../lanes';
import { shortOf } from '../devices';
import { ALL_PROJECTS, CHATS, GENERAL_CHAT, folderChoices, inProject, laneBranch, macUnavailable, projectLabel, shortcutLabel, worktreeCount, worktreeName, type FolderChoice, type LaneGroup, type RepoChoice, type RepoWorktrees } from '../quick';
import { EVERYTHING, TYPES, type QuickType } from '../quickTypes';
import { REUSE_STATE } from '../reusable';
import type { DevicesView, DeviceView, FolderLook, Lane, Load, ProjectIcon as IconSource, ProjectSummary, Session } from '../types';
import { LoadTag } from './LoadTag';
import { filterWords, matches, type PickerInside, type PickerOption, type PickerSection } from './Picker';
import { Icon, SessionGlyph, StatusGlyph } from './primitives';
import { ProjectIcon } from './ProjectSaid';
import { projectKey } from './ProjectSwitcher';
import { scopeWords } from '../orchestrators';

/** A worktree, picked by `id` (its lane id in the quick panel, its folder in a schedule). */
export function laneOption(l: Lane, id: string = l.id): PickerOption {
  return {
    id,
    text: [l.callsign, l.branch ?? '', l.repo, l.project, l.origin === 'main' ? 'main checkout' : ''].join(' '),
    label: l.origin === 'main' ? `${l.callsign} (main checkout)` : l.callsign,
    detail: laneBranch(l),
    lead: <StatusGlyph status={l.glyph} size={10} title="" waiting={laneWaits(l)} />,
  };
}

/** A repo in the quick panel's repo menu, picked by `REPO` and its key (quick.ts `repoKey`), led by
 *  its project's picture (`icon`), with its worktrees `inside` it; its project is said at its line's
 *  end where the menu lists several's. */
export const REPO = 'repo:';
export function repoOption(r: RepoChoice, inside?: PickerInside, withProject = false, icon?: IconSource): PickerOption {
  return { id: `${REPO}${r.key}`, text: `${r.repo} ${r.project}`, label: r.repo, detail: withProject ? r.project : undefined, lead: <ProjectIcon src={icon} size={14} fallback />, inside };
}

const severalProjects = (repos: RepoChoice[]): boolean => new Set(repos.map((r) => r.project)).size > 1;

/** The repo menu's repos, in `repoChoices`' order (the ones with a pinned worktree first,
 *  whatever their project), then the other projects' (`elsewhere`), each with its project
 *  and folded away under the panel's own: with none of its own, as on General chat, they're what
 *  there is to pick. */
export function repoSections(repos: RepoChoice[], elsewhere: RepoChoice[], inside: (r: RepoChoice) => PickerInside, icons: ReadonlyMap<string, IconSource> = new Map()): PickerSection[] {
  const several = severalProjects(repos);
  return [
    { key: 'repos', options: repos.map((r) => repoOption(r, inside(r), several, icons.get(r.project))) },
    { key: 'elsewhere-repos', head: repos.length > 0 ? 'In your other projects' : 'In your projects', folded: repos.length > 0, away: 'in your other projects', options: elsewhere.map((r) => repoOption(r, inside(r), true, icons.get(r.project))) },
  ];
}

/** A worktree's branch beside its name, where that doesn't say it already. */
const branchBeside = (l: Lane): string | null => {
  const branch = laneBranch(l);
  return branch === worktreeName(l) ? null : branch;
};

/** A worktree inside its repo, in the repo menu: by its name there (the main checkout is `main`),
 *  with what a reusable one holds and its branch. */
export function worktreeOption(l: Lane): PickerOption {
  return { id: l.id, text: [worktreeName(l), l.callsign, l.branch ?? '', l.repo, l.project].join(' '), label: worktreeName(l), detail: [l.reuse ? REUSE_STATE[l.reuse] : null, branchBeside(l)].filter(Boolean).join(' · ') || undefined };
}

/** What's inside a repo in the repo menu (quick.ts `repoWorktrees`): its main checkout first, then
 *  the line that makes a new worktree where one can be asked for (`newWorktree`), then the ones
 *  ready for new work and the pinned; the ones that hold other work are behind *N more*. */
export function worktreesInside(w: RepoWorktrees, newWorktree: PickerOption | null): PickerInside {
  return {
    options: [...(w.main ? [worktreeOption(w.main)] : []), ...(newWorktree ? [newWorktree] : []), ...[...w.ready, ...w.pinned].map(worktreeOption)],
    more: [...w.underWay, ...w.others].map(worktreeOption),
    title: 'Its worktrees (→)',
  };
}

/** A new worktree of a repo, picked by `NEW_WORKTREE` and the repo's key. `why`: why one can't be
 *  made from here (start.ts `noWorktreeWhy`), which it then says instead of being picked. */
export const NEW_WORKTREE = 'worktree:new:';
export function newWorktreeOption(r: Pick<RepoChoice, 'key' | 'repo' | 'project'>, title: string, why: string | null): PickerOption {
  return { id: `${NEW_WORKTREE}${r.key}`, text: `new worktree ${r.repo} ${r.project}`, label: 'New worktree', detail: why ?? undefined, title, disabled: why !== null };
}

/** The worktrees what's typed in the repo menu names, each after its repo as the chip says it, with
 *  its branch where that's another name, else its project where the repos say theirs
 *  (`withProject`): those of the repos it doesn't find by themselves, the one a session starts in
 *  now (`at`) first. A new worktree is found by that in the repo it starts in, and in another by
 *  that repo's name with it. */
function worktreesNamed({ repos, at, words, inside, withProject, icons }: { repos: RepoChoice[]; at: RepoChoice | null; words: string[]; inside: (r: RepoChoice) => PickerInside; withProject: (r: RepoChoice) => boolean; icons: ReadonlyMap<string, IconSource> }): PickerOption[] {
  const isAt = (r: RepoChoice) => r.key === at?.key;
  const named = (r: RepoChoice) => isAt(r) || words.some((w) => matches(repoOption(r), [w]));
  return [...repos.filter(isAt), ...repos.filter((r) => !isAt(r))]
    .filter((r) => !matches(repoOption(r), words))
    .flatMap((r) => {
      const beside = { lead: <ProjectIcon src={icons.get(r.project)} size={14} fallback /> };
      const project = withProject(r) ? r.project : null;
      const fresh = named(r) ? inside(r).options.filter((o) => o.id.startsWith(NEW_WORKTREE)) : [];
      return [
        ...r.lanes.map((l) => ({ ...worktreeOption(l), ...beside, label: <RepoAt repo={r.repo} tree={worktreeName(l)} />, detail: branchBeside(l) ?? project ?? undefined })),
        ...fresh.map((o) => ({ ...o, ...beside, label: <RepoAt repo={r.repo} tree={NEW_TREE} />, detail: o.detail ?? project ?? undefined })),
      ];
    });
}

/** A new worktree, said after its repo. */
export const NEW_TREE = 'new worktree';

/** The worktree a session starts in, as it's said after its repo: `fresh` for a new one, and none
 *  where the repo is the one folder. */
export function treeAt(lane: Lane, fresh: boolean): string | null {
  if (fresh) return NEW_TREE;
  const name = worktreeName(lane);
  return name === lane.repo ? null : name;
}

/** Where a session starts, in a word or two: its repo, and the worktree in it where that isn't the
 *  one it nearly always is. */
export function RepoAt({ repo, tree }: { repo: string; tree: string | null }) {
  if (!tree) return repo;
  return (
    <span className="ca-quick-at">
      <span>{repo}</span>
      <i> / </i>
      <span>{tree}</span>
    </span>
  );
}

/** The schedule dialog's worktree menu's sections, from quick.ts `laneGroups`: a repo's worktrees other than its
 *  main checkout and reusable ones folded away under a heading of their own. */
export function laneSections(groups: LaneGroup[], id?: (l: Lane) => string): PickerSection[] {
  return groups.map((g) => ({
    key: g.more ? `more:${g.label}` : g.label,
    head: g.more ? `${g.label} · other worktrees` : g.label,
    options: g.lanes.map((l) => laneOption(l, id?.(l))),
    folded: g.more,
  }));
}

/** A general chat: a question for none of your repos, in a folder of its own among Codealong's
 *  chats, apart from every worktree. */
export function chatOption(id: string, size = 12): PickerOption {
  return { id, text: 'general chat question no project no repo', label: GENERAL_CHAT, detail: 'In no repo: a folder of its own', lead: <Icon name="message-circle" size={size} /> };
}

/** The id of a folder row that adds the folder to `project` (to a project of its own with none). */
export const ADD_FOLDER = 'folder:add:';

/** The project an `ADD_FOLDER` row adds to, none for a project of its own; undefined for any
 *  other row. */
export function addsTo(id: string): string | null | undefined {
  return id.startsWith(ADD_FOLDER) ? id.slice(ADD_FOLDER.length) || null : undefined;
}

/** A folder's path typed in the worktree menu, as rows (quick.ts `folderChoices`): the worktree
 *  the board has there, adding it to a project, why it can't be added, and folders in it to go on
 *  typing from. Each row's text has what's typed, which the filter matches. */
export function folderOptions(choices: FolderChoice[], typed: string, lanes: readonly Lane[]): PickerOption[] {
  return choices.flatMap((c): PickerOption[] => {
    switch (c.kind) {
      case 'worktree': {
        const l = lanes.find((x) => x.id === c.lane);
        return l ? [{ ...laneOption(l), text: typed }] : [];
      }
      case 'add':
        return [{ id: `${ADD_FOLDER}${c.project ?? ''}`, text: typed, label: c.label, detail: c.detail, lead: <Icon name="folder-plus" size={12} /> }];
      case 'refused':
        return [{ id: 'folder:refused', text: typed, label: c.why, disabled: true, lead: <Icon name="folder" size={12} /> }];
      case 'into':
        return [{ id: `folder:into:${c.path}`, text: `${typed} ${c.path}`, label: c.label, detail: c.path, lead: <Icon name="folder" size={12} />, fill: `${c.path}/` }];
    }
  });
}

/** The worktree menu's way to a folder it doesn't list: picked, it puts `start` (quick.ts
 *  `folderStart`) in the filter, to type the folder's name after. */
export function anotherFolderOption(start: string): PickerOption {
  return { id: 'folder:another', text: 'another folder new project path', label: 'Another folder…', detail: 'New, or not listed here: type its path', lead: <Icon name="folder-plus" size={14} />, fill: start };
}

/** What the quick panel's repo menu lists while a folder's path is typed in it (`folderOptions`),
 *  from what the engine found there (`looked`): nothing until it has answered. */
export function folderMenu(looked: FolderLook | null, current: string, projects: readonly Pick<ProjectSummary, 'name'>[], typed: string, lanes: readonly Lane[]): PickerSection[] {
  return looked ? [{ key: 'folder', options: folderOptions(folderChoices(looked, current, projects.map((p) => p.name)), typed, lanes) }] : [];
}

/** What the quick panel's repo menu lists: the repos of the project the panel lists and the other
 *  projects' (`repoSections`), each with its worktrees `inside` it, and in sight under them a
 *  general chat (`chat`, the folder one starts in) and a folder the list doesn't have (from
 *  `folderStart`, none on another machine). What's typed finds the repos it names, and the
 *  worktrees of the others, so one you know by name is a pick away; `at` is the repo a session
 *  starts in now, whose line says the worktree in it, `tree`, whichever it is (asked 2027-01-01). */
export function repoMenu({ typed, chat, folderStart, repos, elsewhere, at, tree, current, inside, icons = new Map() }: { typed: string; chat: Lane | null; folderStart: string | null; repos: RepoChoice[]; elsewhere: RepoChoice[]; at: RepoChoice | null; tree: string | null; current: string; inside: (r: RepoChoice) => PickerInside; icons?: ReadonlyMap<string, IconSource> }): PickerSection[] {
  const words = filterWords(typed);
  const several = severalProjects(repos);
  const named = () => worktreesNamed({ repos: [...repos, ...elsewhere], at, words, inside, withProject: (r) => several || !inProject(r, current), icons });
  const withTree = (o: PickerOption): PickerOption => (at && o.id === `${REPO}${at.key}` ? { ...o, label: <RepoAt repo={at.repo} tree={tree} /> } : o);
  return [
    ...repoSections(repos, elsewhere, inside, icons).map((s) => ({ ...s, options: s.options.map(withTree) })),
    ...(words.length === 0 ? [] : [{ key: 'worktrees', options: named() }]),
    { key: 'elsewhere', apart: true, options: [...(chat ? [chatOption(chat.id, 14)] : []), ...(folderStart === null ? [] : [anotherFolderOption(folderStart)])] },
  ];
}

/** A session, with the worktree it works in. */
export function sessionOption(lane: Lane, s: Session, now: number): PickerOption {
  // An orchestrator is in Codealong's chats, and called Orchestrator: it's for what it keeps watch over.
  const scope = s.orchestrator ? scopeWords(s.orchestrator.project) : null;
  const where = scope ?? (lane.startsChats ? GENERAL_CHAT : `${lane.project} · ${lane.callsign}`);
  return {
    id: s.key,
    text: [s.title, scope ?? '', lane.project, lane.repo, lane.callsign, lane.branch ?? '', s.account, lane.startsChats ? 'chat' : ''].join(' '),
    label: s.title,
    detail: `${where} · ${s.account}`,
    lead: <SessionGlyph s={s} size={10} title="" />,
    trail: (
      <span className="ca-picker-trail" title={`Last active ${new Date(s.lastActivity).toLocaleString()}`}>
        {s.archived ? 'Archived' : ago(s.lastActivity, now)}
      </span>
    ),
  };
}

/** What waits on you in a project, on its line of the project menu. */
function ProjectCounts({ needs, unread }: { needs: number; unread: number }) {
  return (
    <span className="ca-quick-counts">
      {needs > 0 && (
        <span className="ca-projswitch-action is-needs" title={`${needs} need you`}>
          <StatusGlyph status="needs" size={10} title="" />
          {needs}
        </span>
      )}
      {unread > 0 && (
        <span className="ca-projswitch-action is-unread" title={`${unread} finished`}>
          <StatusGlyph status="unread" size={10} title="" />
          {unread}
        </span>
      )}
    </span>
  );
}

/** The quick panel's project menu, as in the main window's switcher: the projects, then All
 *  projects set apart, with General chat, for a question that belongs to none of them. Each says
 *  what waits on you there (`counts`) and the key that goes to it, General chat's being its
 *  shortcut. */
export function projectMenu(projects: ProjectSummary[], counts: Record<string, { needs: number; unread: number }>, chatShortcut: string | null | undefined): PickerSection[] {
  const projectOption = (name: string, icon?: ProjectSummary['icon']): PickerOption => ({
    id: name,
    text: name === CHATS ? `${GENERAL_CHAT} question no project no repo` : name,
    label: projectLabel(name),
    detail: name === CHATS ? 'A question for none of your repos' : undefined,
    lead: name === ALL_PROJECTS ? <Icon name="stack" size={14} /> : name === CHATS ? <Icon name="message-circle" size={14} /> : <ProjectIcon src={icon} size={14} fallback />,
    trail: (
      <>
        <ProjectCounts needs={counts[name]?.needs ?? 0} unread={counts[name]?.unread ?? 0} />
        <span className="ca-projswitch-key">{name === CHATS ? shortcutLabel(chatShortcut) : projectKey(name, projects)}</span>
      </>
    ),
  });
  return [
    { key: 'projects', options: projects.map((p) => projectOption(p.name, p.icon)) },
    { key: 'all', head: <span className="ca-picker-sep" />, options: [projectOption(ALL_PROJECTS), projectOption(CHATS)] },
  ];
}

/** The types' menu: everything, then each type there's any of in what the panel lists (`howMany`), and
 *  the one picked (`now`) whether there is or not. */
export function typesMenu(howMany: ReadonlyMap<QuickType, number>, now: QuickType | null): PickerSection[] {
  const there = TYPES.filter((t) => t.id === now || (howMany.get(t.id) ?? 0) > 0);
  return [
    {
      key: 'types',
      options: [
        { id: EVERYTHING, text: EVERYTHING, label: EVERYTHING, lead: <span className="ca-picker-check" /> },
        ...there.map((t): PickerOption => ({ id: t.id, text: t.label, label: t.label, lead: <Icon name={t.icon} size={14} />, trail: <span className="ca-quick-howmany">{howMany.get(t.id) ?? 0}</span> })),
      ],
    },
  ];
}

/** The machine menu's id for this machine; the others go by their short ids, which are hex. */
export const HERE = 'here';

/** The quick panel's machine menu: this machine (its worktrees `lanes`, how busy it is `load`),
 *  then your other machines, each with how many worktrees it has in the project picked, or why
 *  a session can't start there now. */
export function machineMenu(devices: DevicesView, macs: DeviceView[], lanes: Lane[], load: Load | null | undefined, current: string, now: number): PickerSection[] {
  // On General chat, each machine's worktrees: its chats are in none.
  const scope = current === CHATS ? ALL_PROJECTS : current;
  const count = (short: string | null) => worktreeCount((short ? devices.lanes.filter((l) => shortOf(l.id) === short) : lanes).filter((l) => !l.startsChats && inProject(l, scope)).length, scope);
  const here = devices.me.name || 'This machine';
  return [
    {
      key: 'macs',
      options: [
        { id: HERE, text: `${here} this machine this mac`, label: here, detail: `This machine · ${count(null)}`, lead: <Icon name="device-desktop" size={14} />, trail: load ? <LoadTag load={load} name={here} plain /> : undefined },
        ...macs.map((d) => {
          const { away, off, title } = macUnavailable(d, now);
          return {
            id: d.short,
            text: d.name,
            label: d.name,
            detail: away ?? off ?? count(d.short),
            lead: <i className={`ca-labeldot is-${d.color}`} aria-hidden="true" />,
            trail: d.load && !away ? <LoadTag load={d.load} name={d.name} plain /> : undefined,
            disabled: !!(away || off),
            title,
          };
        }),
      ],
    },
  ];
}
