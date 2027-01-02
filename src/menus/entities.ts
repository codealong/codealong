// Right-click menus and actions for worktrees, PRs, files, links, repos, labels, todos and
// schedules (re-exported by menus.ts).

import { labelAhead, seenAhead } from '../ahead';
import { chromeProfiles, expandAttachments, openInChrome, openUrl, setPrNudge, setPrPrimary, setReusable } from '../api';
import { copyText } from '../clipboard';
import { showContextMenu, type MenuAction, type MenuGroup, type MenuImage, type MenuSpec } from '../contextMenu';
import { dueChoices } from '../due';
import { openInMenu, opensInEditor } from '../editors';
import { count } from '../format';
import { seenable } from '../lanes';
import { asksYou, mayApprove } from '../prStatus';
import { errorText, type Report } from '../report';
import { reviewsSnoozeMenu } from '../snooze';
import { reviewChange, STATUSES, STATUS_WORD, todosPrompt, waitingChange, type TodoOp } from '../todos';
import type { ChromeProfile, Label, Lane, PathKind, Pr, PrItem, Profile, Schedule, Session, Todo } from '../types';
import { revealWords, cleanUpItem, copyItem, deleteItem, desktopItem, type Editors, item, laidOut, newSessionItem, prItem, reuseItem, sections, some } from './shared';

export interface LanesCan {
  report: Report;
  /** Pins them to this window's own list, or unpins them. */
  pin?: MenuAction;
  /** Asks to remove the ones that can go, where the window has a dialog for it. */
  cleanUp?: (lanes: Lane[]) => void;
  /** Add them to a board, where the window has boards. */
  boards?: MenuSpec;
  keys?: boolean | 'chords';
}

/** What can be done to several worktrees at once, by the names a worktree's or a session's keys
 *  go by (`keyed`: E marks seen, P pins): marking their sessions seen, as E does on a worktree,
 *  and what a worktree's menu does that makes sense for several. */
export interface LanesActions {
  seen?: MenuAction;
  reuse?: MenuAction;
  cleanUp?: MenuAction;
  pin?: MenuAction;
  copyPath?: MenuAction;
  copyBranch?: MenuAction;
  /** How many of their sessions Mark as seen takes. */
  takes: Record<'seen', number>;
}

export function lanesActions(lanes: Lane[], can: LanesCan): LanesActions {
  const { report } = can;
  const seen = lanes.flatMap((l) => l.sessions.filter((s) => !s.visitor && seenable(s)).map((s) => s.key));
  // Only the worktrees that can be reused take it, as one's menu offers it.
  const reusable = lanes.filter((l) => reuseItem(l, report));
  const reused = reusable.length > 0 && reusable.every((l) => l.reuse != null);
  const setReuse = () => void Promise.all(reusable.map((l) => setReusable(l.id, !reused))).catch((e: unknown) => report.error(errorText(e)));
  const lines = (list: (string | null | undefined)[]) => list.filter((x): x is string => !!x).join('\n');
  return {
    seen: seen.length > 0 ? { label: `Mark ${count(seen.length, 'session')} as seen`, run: () => void seenAhead(seen).catch((e: unknown) => report.error(errorText(e))) } : undefined,
    reuse: reusable.length > 0 ? { label: 'Reuse for new work', checked: reused, run: setReuse } : undefined,
    cleanUp: cleanUpItem(lanes, can.cleanUp),
    pin: can.pin,
    copyPath: copyItem(lanes.length === 1 ? 'Copy path' : 'Copy paths', lines(lanes.map((l) => l.path)), 'worktree paths', report),
    copyBranch: copyItem(lanes.length === 1 ? 'Copy branch name' : 'Copy branch names', lines(lanes.map((l) => l.branch)), 'branch names', report),
    takes: { seen: seen.length },
  };
}

/** The order of the menu of several worktrees picked together, as one worktree's menu has them. */
const LANES_MENU = [['seen'], ['boards'], ['reuse', 'cleanUp'], ['pin'], ['copyPath', 'copyBranch']] as const;

/** The menu of several worktrees picked together. */
export function lanesMenu(lanes: Lane[], can: LanesCan): MenuSpec {
  return laidOut(LANES_MENU, lanesActions(lanes, can), { boards: can.boards ?? [] }, can.keys);
}

/** What a window can do to several PRs picked together (the main window's PRs). */
export interface PrsCan {
  report: Report;
  /** Approves these, each as you, one after another: the ones you may (prStatus.ts `mayApprove`). */
  approve?: (prs: PrItem[]) => void;
  /** Pins them to this window's own list, or unpins them. */
  pin?: MenuAction;
  /** Add them to a board, where the window has boards. */
  boards?: MenuSpec;
  keys?: boolean | 'chords';
}

/** What can be done to several PRs at once, by the names a row's keys go by (`keyed`: P pins
 *  them), each saying how many where it takes only some. */
export interface PrsActions {
  github?: MenuAction;
  approve?: MenuAction;
  snooze?: MenuGroup;
  pin?: MenuAction;
  copyLink?: MenuAction;
  copyBranch?: MenuAction;
  /** How many of them each takes. */
  takes: Record<'approve' | 'snooze', number>;
}

/** Whether you're asked to review it, or it waits on you to merge it, and it's still open: what
 *  Snooze takes. */
function asksYourReview(p: PrItem): boolean {
  return (asksYou(p) || !!p.waitsToMerge) && p.state !== 'merged' && p.state !== 'closed';
}

export function prsActions(prs: PrItem[], can: PrsCan): PrsActions {
  const { report } = can;
  const asked = prs.filter(asksYourReview);
  const approvable = prs.filter(mayApprove);
  const n = (list: unknown[]) => count(list.length, 'PR');
  // One after another, so they open in the list's order.
  const openAll = () => void prs.reduce<Promise<unknown>>((before, p) => before.then(() => openUrl(p.url)), Promise.resolve()).catch((e: unknown) => report.error(errorText(e)));
  const lines = (list: (string | null | undefined)[]) => list.filter((x): x is string => !!x).join('\n');
  return {
    github: prs.length > 0 ? { label: `Open ${n(prs)} on GitHub`, run: openAll } : undefined,
    approve: can.approve && approvable.length > 0 ? { label: `Approve ${n(approvable)}`, run: () => can.approve?.(approvable) } : undefined,
    snooze: asked.length > 0 ? reviewsSnoozeMenu(asked, Date.now(), (act) => void act.catch((e: unknown) => report.error(errorText(e))), !!can.keys) : undefined,
    pin: can.pin,
    copyLink: copyItem(prs.length === 1 ? 'Copy link' : 'Copy links', lines(prs.map((p) => p.url)), 'PR links', report),
    copyBranch: copyItem(prs.length === 1 ? 'Copy branch name' : 'Copy branch names', lines(prs.map((p) => p.head)), 'branch names', report),
    takes: { approve: approvable.length, snooze: asked.length },
  };
}

/** The order of the menu of several PRs picked together, as one PR's menu has them. */
const PRS_MENU = [['github'], ['approve', 'snooze'], ['pin'], ['boards'], ['copyLink', 'copyBranch']] as const;

/** The menu of several PRs picked together. */
export function prsMenu(prs: PrItem[], can: PrsCan): MenuSpec {
  return laidOut(PRS_MENU, prsActions(prs, can), { boards: can.boards ?? [] }, can.keys);
}

export interface LaneCan {
  report: Report;
  /** Opens one of its targets: its terminal, an editor, Finder, its app in the browser. */
  open: (lane: Lane, target: string) => void;
  /** Shows it in the main window, from the other windows. */
  reveal?: () => void;
  editors?: Editors;
  /** New session here…, when it's more than the quick panel on the worktree. */
  newSession?: () => void;
  /** Set preview URL…, where there's a dialog for it. */
  setPreview?: () => void;
  /** Settings › Automation with the worktree's repo picked, where Settings is. */
  automation?: (repo: string) => void;
  /** Add to todo and Remove from todo, where the todos are. */
  todos?: MenuSpec;
  /** Asks to remove it, where the window has a dialog for it (the main window). */
  cleanUp?: (lanes: Lane[]) => void;
  /** Asks to delete it with what only it has, where the window has a dialog for it. */
  deleteWorktree?: (lane: Lane) => void;
  /** Pins it to this window's own list. */
  pin?: MenuAction;
  /** What's on the desktop, as `ref:key`, for Pin to desktop. */
  desktop?: ReadonlySet<string>;
  /** Add to board, and Remove from board on the board it's on. */
  boards?: MenuSpec;
  /** Shows the main window's keys beside the actions they run: letters (`KEYS`), or chords
   *  (`CHORDS`) where letters alone do nothing, as in Sessions. */
  keys?: boolean | 'chords';
}

/** A worktree's actions by name, as `SessionActions` are a session's. */
export interface LaneActions {
  open?: MenuAction;
  /** A new terminal in it, on this Mac (⌃`). */
  terminal?: MenuAction;
  editor?: MenuAction;
  openIn?: MenuGroup;
  finder?: MenuAction;
  preview?: MenuAction;
  pr?: MenuAction;
  reveal?: MenuAction;
  newSession?: MenuAction;
  setPreview?: MenuAction;
  automation?: MenuAction;
  reuse?: MenuAction;
  cleanUp?: MenuAction;
  delete?: MenuAction;
  pin?: MenuAction;
  desktop?: MenuAction;
  copyPath?: MenuAction;
  copyBranch?: MenuAction;
  copyPr?: MenuAction;
  copyPreview?: MenuAction;
}

export function laneActions(lane: Lane, can: LaneCan): LaneActions {
  const { report } = can;
  const target = (id: string | null | undefined, label?: string) => {
    const t = lane.targets.find((x) => x.id === id);
    return id && t ? { label: label ?? t.label, enabled: !t.disabled, run: () => can.open(lane, id) } : undefined;
  };
  // The default open first, whatever it is; the others where they aren't it.
  const other = (id: string) => (id === lane.defaultTarget ? undefined : target(id));
  const main = lane.defaultTarget;
  // A new terminal here, after the default open, or as it where it's the default (no sessions).
  const terminal = lane.device ? undefined : target('l|terminal');
  return {
    open: main && !(terminal && main === 'l|terminal') ? { label: lane.targets.find((t) => t.id === main)?.label ?? 'Open', run: () => can.open(lane, main) } : undefined,
    terminal,
    // Open in <yours>, then the other editors installed here.
    editor: other('l|editor'),
    openIn: can.editors && opensInEditor(lane) ? (item(openInMenu(can.editors.apps, can.editors.icons, (id) => can.open(lane, id))) as MenuGroup | undefined) : undefined,
    finder: other('l|finder'),
    preview: other('l|preview'),
    pr: prItem(lane, report),
    reveal: can.reveal && { label: revealWords('Sessions'), run: can.reveal },
    newSession: newSessionItem(lane, can.newSession),
    setPreview: can.setPreview && !lane.device ? { label: lane.preview?.set ? 'Change preview URL…' : 'Set preview URL…', run: can.setPreview } : undefined,
    automation: can.automation && lane.repoSlug && !lane.device ? { label: `Automation for ${lane.repoSlug}…`, run: () => can.automation?.(lane.repoSlug ?? '') } : undefined,
    reuse: reuseItem(lane, report),
    cleanUp: cleanUpItem([lane], can.cleanUp),
    delete: deleteItem(lane, can.deleteWorktree),
    pin: can.pin,
    desktop: can.desktop ? desktopItem('worktree', lane.id, can.desktop, report) : undefined,
    copyPath: copyItem('Copy path', lane.path, 'worktree path', report),
    copyBranch: copyItem('Copy branch name', lane.branch, 'branch name', report),
    copyPr: copyItem('Copy PR link', lane.pr?.url, 'PR link', report),
    copyPreview: copyItem('Copy preview URL', lane.preview?.url, 'preview URL', report),
  };
}

/** The order of a worktree's menu: opening it, its PR, showing it and starting in it; the
 *  window's todos; whether it's reused, and cleaning it up; pins; copying its path, branch and
 *  links. */
const LANE_MENU = [
  ['open', 'terminal', 'editor', 'openIn', 'finder', 'preview', 'pr', 'reveal', 'newSession', 'setPreview', 'automation'],
  ['todos', 'boards'],
  ['reuse', 'cleanUp', 'delete'],
  ['pin', 'desktop'],
  ['copyPath', 'copyBranch', 'copyPr', 'copyPreview'],
] as const;

/** A worktree's menu, as every window has it. */
export function laneMenu(lane: Lane, can: LaneCan): MenuSpec {
  return laidOut(LANE_MENU, laneActions(lane, can), { todos: can.todos ?? [], boards: can.boards ?? [] }, can.keys);
}

export interface FileCan {
  report: Report;
  /** Your editor (`[apps] editor`), which Open in names. */
  editor: Profile;
  /** Opens it in Codealong's file preview, as a click does. */
  preview?: () => void;
  /** In the app that opens its kind, as a double-click in the Finder (launch.rs `open_file`). */
  open: () => void;
  /** In your editor, at the path's line where it gave one. */
  edit: () => void;
  reveal: () => void;
  /** Opens a terminal of Codealong's own at the folder, or at a file's parent folder. */
  ownTerminal?: () => void;
  /** Opens your terminal app (`[apps] terminal`, when it isn't Codealong) at the folder, or at a
   *  file's parent folder. */
  terminal?: { name: string; run: () => void };
  /** For a picture: puts it on the clipboard as one, to paste into a message or another app. */
  copyImage?: () => void;
}

/** A file's menu, wherever a conversation names one (Markdown.tsx `PathCode`, `FileLink`). A
 *  folder has no Open: opening one shows it in the Finder, as Reveal does. */
export function fileMenu(path: string, kind: PathKind, can: FileCan): MenuSpec {
  const preview: MenuSpec = can.preview ? [{ label: kind === 'file' ? 'Preview' : 'Look inside', run: can.preview }] : [];
  const open: MenuSpec = kind === 'file' ? [{ label: 'Open', run: can.open }] : [];
  const terminals: MenuAction[] = [
    ...(can.ownTerminal ? [{ label: 'New terminal in Codealong', run: can.ownTerminal }] : []),
    ...(can.terminal ? [{ label: kind === 'file' ? `Open folder in ${can.terminal.name}` : `Open in ${can.terminal.name}`, run: can.terminal.run }] : []),
  ];
  const copy = copyItem('Copy path', path, 'path', can.report);
  const copies: MenuAction[] = [...(can.copyImage ? [{ label: 'Copy image', run: can.copyImage }] : []), ...(copy ? [copy] : [])];
  return sections([...preview, ...open, { label: `Open in ${can.editor.name}`, run: can.edit }, { label: 'Reveal in Finder', run: can.reveal }], terminals, copies);
}

/** The menu of a file on another machine that a conversation here names: the preview, and a copy of
 *  it brought here to open or keep, but for a folder or one macOS protects there. */
export function awayFileMenu(path: string, can: { report: Report; preview: () => void; open?: () => void; save?: () => void; copyImage?: () => void }): MenuSpec {
  const copy = copyItem('Copy path', path, 'path', can.report);
  return sections([{ label: 'Preview', run: can.preview }, ...(can.open ? [{ label: 'Open locally', run: can.open }] : []), ...(can.save ? [{ label: 'Save copy…', run: can.save }] : [])], [...(can.copyImage ? [{ label: 'Copy image', run: can.copyImage }] : []), ...(copy ? [copy] : [])]);
}

/** A kept picture's menu (DescriptionEditor.tsx `KeptImage`: one pasted into a prompt or a
 *  todo): Open does what a click does, and Copy image puts the picture on the clipboard. It's
 *  Codealong's own copy, so it has no path worth copying or folder worth showing. */
export function keptImageMenu(can: { open: () => void; copy: () => void }): MenuSpec {
  return sections([{ label: 'Open', run: can.open }], [{ label: 'Copy image', run: can.copy }]);
}

/** A web link's menu, wherever a window shows one (Markdown.tsx `Link`, a session's pages in its
 *  header): Open link does what a click does (engine/open.rs `open_link`: a worktree's app in its
 *  preview's browser profile, a page a session made in its account's), then a section for each
 *  browser's profiles in the order received (`[apps] browser` first), then the link copied. A
 *  profile is named as its browser's picker names it, with the account signed in to it where two
 *  in the same browser share a name. */
export function linkMenu(url: string, profiles: ChromeProfile[], can: { report: Report }): MenuSpec {
  const tried = (work: Promise<void>) => void work.catch((e: unknown) => can.report.error(errorText(e)));
  const groups: { browser: 'chrome' | 'aside'; list: ChromeProfile[] }[] = [];
  for (const p of profiles) {
    const browser = p.browser ?? 'chrome';
    let group = groups.find((g) => g.browser === browser);
    if (!group) {
      group = { browser, list: [] };
      groups.push(group);
    }
    group.list.push(p);
  }
  const browserSections: MenuAction[][] = groups.map(({ browser, list }) => {
    const word = browser === 'aside' ? 'Aside' : 'Chrome';
    const shared = (p: ChromeProfile) => list.filter((o) => o.name.toLowerCase() === p.name.toLowerCase()).length > 1;
    const named = (p: ChromeProfile) => (shared(p) ? `${p.name} · ${p.email ?? p.dir}` : p.name);
    return list.map((p) => ({ label: list.length === 1 ? `Open in ${word}` : `Open in ${word} (${named(p)})`, run: () => tried(openInChrome(url, p)) }));
  });
  const copy = copyItem('Copy link', url, 'link', can.report);
  return sections([{ label: 'Open link', run: () => tried(openUrl(url)) }], ...browserSections, copy ? [copy] : []);
}

/** Shows a web link's menu (`linkMenu`) for a right-click on it, once Chrome's profiles are read.
 *  Profiles that can't be read leave their items out: the link still opens and copies. */
export function showLinkMenu(url: string, report: Report): void {
  void chromeProfiles()
    .catch(() => [])
    .then((profiles) => showContextMenu(linkMenu(url, profiles, { report })));
}

/** A repo's heading isn't a row the keyboard selects, so its menu shows no keys. */
export interface RepoCan {
  report: Report;
}

/** The order of a repo's menu, where Sessions groups sessions by repo: its page on GitHub, and
 *  its name copied. */
const REPO_MENU = [['github'], ['copyName']] as const;

/** A repo's menu, on its heading in Sessions grouped by repo. `slug` is its name on GitHub, where
 *  it has one. */
export function repoMenu(repo: { name: string; slug: string | null }, can: RepoCan): MenuSpec {
  const { slug } = repo;
  const github = slug ? { label: 'Open on GitHub', run: () => void openUrl(`https://github.com/${slug}`).catch((e: unknown) => can.report.error(errorText(e))) } : undefined;
  return laidOut(REPO_MENU, { github, copyName: copyItem('Copy repo name', slug ?? repo.name, 'repo name', can.report) }, {});
}

export interface PrCan {
  report: Report;
  /** Opens it on GitHub, where that does more (the quick panel closes first). */
  open?: () => void;
  /** Opens the session that last worked on it, where it lives. */
  session?: { lane: Lane; session: Session; open: () => void };
  /** Review with…'s choices: the Codex app, or a session on a review prompt. */
  review?: MenuAction[];
  /** Shows it in the main window, from the other windows. */
  reveal?: () => void;
  /** Approves it, where you may: it's open and it isn't yours (prStatus.ts `mayApprove`). */
  approve?: () => void;
  /** Snooze review (snooze.ts `reviewSnoozeMenu`), when it waits on your review, or Snooze, when
   *  it waits on you to merge it. */
  snooze?: MenuGroup;
  /** Shows the worktree it's checked out in. */
  showLane?: { lane: Lane; run: () => void };
  /** Pin PR or Unpin PR, where PRs are listed (the main window). */
  pin?: MenuAction;
  /** What's on the desktop, as `ref:key`, for Pin to desktop: for a PR the board lists, which
   *  has a key. */
  desktop?: ReadonlySet<string>;
  /** Add to board, and Remove from board on the board it's on. */
  boards?: MenuSpec;
  /** The board's lanes, for Primary session's choices: the PR's sessions in them. */
  lanes?: readonly Lane[];
}

/** Nudge its session on updates, checked while it's on: for a PR the board lists, which has a
 *  key, while it's open. Each PR's own, off until turned on unless `[pull_requests]
 *  nudge_by_default` turns it on for yours; only its primary session is told (nudges.rs). */
function nudgeItem(pr: { key?: string; state?: Pr['state']; nudge?: boolean }, report: Report): MenuAction | undefined {
  const { key, state } = pr;
  if (!key || !state || state === 'merged' || state === 'closed') return undefined;
  const on = !!pr.nudge;
  return { label: 'Nudge its session on updates', checked: on, run: () => void setPrNudge(key, !on).catch((e: unknown) => report.error(errorText(e))) };
}

/** Primary session: an open PR's sessions on this Mac, its primary one checked, when it has more
 *  than one that can be (board.rs `pr_primary`: not an archived one). The one picked is the one a nudge tells, as `codealong pr
 *  nudge --session` makes it, and stays so until another is. */
function primaryItem(pr: { key?: string; state?: Pr['state']; primary?: string; sessions?: PrItem['sessions'] }, lanes: readonly Lane[] | undefined, report: Report): MenuGroup | undefined {
  const { key, state } = pr;
  if (!key || !lanes || !state || state === 'merged' || state === 'closed') return undefined;
  const sessions = (pr.sessions ?? []).flatMap((x) => lanes.find((l) => l.id === x.lane && !l.device)?.sessions.find((s) => s.key === x.key && !s.archived) ?? []);
  if (sessions.length < 2) return undefined;
  const pick = (s: Session) => void setPrPrimary(key, s.key).catch((e: unknown) => report.error(errorText(e)));
  return { label: 'Primary session', items: sessions.map((s) => ({ label: `${s.title} · ${s.account}`, checked: s.key === pr.primary, run: () => pick(s) })) };
}

/** A PR's menu: opening it, its session, reviewing it, showing it; approving it, snoozing your
 *  review, having its sessions told of what happens on it and which one; pinning it; its worktree
 *  and copying its link and branch. */
export function prMenu(pr: Pick<Pr, 'url' | 'number'> & { head?: string | null; key?: string; state?: Pr['state']; nudge?: boolean; primary?: string; sessions?: PrItem['sessions'] }, can: PrCan): MenuSpec {
  const { report } = can;
  const s = can.session;
  return sections(
    [
      { label: 'Open on GitHub', run: can.open ?? (() => void openUrl(pr.url).catch((e: unknown) => report.error(errorText(e)))) },
      ...(s ? [{ label: s.session.live ? 'Open its session' : 'Open its latest session', run: s.open }] : []),
      ...(can.review ? [{ label: 'Review with', items: can.review }] : []),
      ...(can.reveal ? [{ label: revealWords('PRs'), run: can.reveal }] : []),
    ],
    [...(can.approve ? [{ label: `Approve #${pr.number}`, run: can.approve }] : []), ...some(can.snooze), ...some(nudgeItem(pr, report)), ...some(primaryItem(pr, can.lanes, report))],
    [...some(can.pin), ...(can.desktop && pr.key ? [desktopItem('pr', pr.key, can.desktop, report)] : [])],
    can.boards ?? [],
    [
      ...(can.showLane ? [{ label: `Show worktree ${can.showLane.lane.callsign}`, run: can.showLane.run }] : []),
      ...some(copyItem('Copy link', pr.url, 'PR link', report)),
      ...some(copyItem('Copy branch name', pr.head, 'branch name', report)),
    ],
  );
}

/** One way to open a PR's changed file in an editor: the editor's name and icon, and the run. */
export interface FileOpen {
  editor: string;
  icon?: MenuImage;
  run: () => void;
}

/** What a window can do with a PR's changed file. */
export interface PrFileCan {
  report: Report;
  /** As a diff, where an editor of yours opens one (the board's `apps.diffEditor`). */
  diff?: FileOpen;
  /** At its first change, in your editor, where a worktree on this Mac holds the PR. */
  file?: FileOpen & { line: number | null };
  github: () => void;
}

/** A PR's changed file's menu (PrFiles.tsx): opening it as a diff or at its first change in your
 *  editor, on GitHub, and copying its path. */
export function prFileMenu(path: string, can: PrFileCan): MenuSpec {
  const { diff, file } = can;
  return sections(
    [
      ...(diff ? [{ label: `Open diff in ${diff.editor}`, icon: diff.icon, run: diff.run }] : []),
      ...(file ? [{ label: file.line ? `Open in ${file.editor} at line ${file.line}` : `Open in ${file.editor}`, icon: file.icon, run: file.run }] : []),
      { label: 'Open on GitHub', run: can.github },
    ],
    some(copyItem('Copy path', path, 'path', can.report)),
  );
}

/** How a window changes todos, for the items that do: status, waiting, due date, labels and
 *  project. An item shows only where the window has what it needs. */
export interface TodoEdit {
  /** Runs a change: through the main window's store, which shows it at once, or straight to the
   *  engine (`todoOp`), whose board shows it. */
  run: (op: TodoOp) => void;
  /** Every todo, for Mark as waiting and Stop waiting: what a todo waits on is other todos. */
  todos?: Todo[];
  /** The labels to put on a todo or take off, for Labels. */
  labels?: Label[];
  /** The projects a todo can be in, for Move to project. */
  projects?: string[];
  /** Pick a date…: the todo panel's date picker. */
  pickDate?: (t: Todo) => void;
  /** Says what stopping waits changed, with the changes that put it back (the main window's
   *  undo). Without it, the window's report says it. */
  stopped?: (said: string, undo: TodoOp[]) => void;
}

/** Mark as waiting or Stop waiting (`waitingChange`), from a menu or a key. */
export function toggleWaiting(ts: Todo[], edit: TodoEdit, report: Report) {
  const w = edit.todos && waitingChange(ts, edit.todos);
  if (!w) return;
  for (const op of w.ops) edit.run(op);
  if (w.said) {
    if (edit.stopped) edit.stopped(w.said, w.undo);
    else report.info(w.said);
  }
}

/** Todo, In progress and Done, the one they're all at checked. */
function statusItems(ts: Todo[], edit: TodoEdit): MenuSpec {
  return STATUSES.map((st) => ({ label: STATUS_WORD[st], checked: ts.every((t) => t.status === st), run: () => ts.forEach((t) => edit.run({ op: 'update', id: t.id, patch: { status: st } })) }));
}

function waitingItems(ts: Todo[], edit: TodoEdit, report: Report): MenuSpec {
  const w = edit.todos && waitingChange(ts, edit.todos);
  return w ? [{ label: w.label, run: () => toggleWaiting(ts, edit, report) }] : [];
}

/** Ready for review, or Back to in progress (`reviewChange`). */
function reviewItems(ts: Todo[], edit: TodoEdit): MenuSpec {
  const r = reviewChange(ts);
  return r ? [{ label: r.label, run: () => r.ops.forEach((op) => edit.run(op)) }] : [];
}

/** The Due date submenu: the days `dueChoices` offers, any day in the panel's picker (for one
 *  todo), and taking it off. A day is checked when every todo is due then. The todo card's strip
 *  has it as Due… (TodoCard.tsx). */
export function dueItem(ts: Todo[], edit: TodoEdit): MenuGroup {
  const set = (due: string | null) => ts.forEach((t) => edit.run({ op: 'update', id: t.id, patch: { due } }));
  const same = ts.every((t) => t.due === ts[0].due) ? ts[0].due : null;
  const pick = edit.pickDate;
  return {
    label: 'Due date',
    items: [
      ...dueChoices(Date.now()).map((c) => ({ label: c.label, checked: same === c.due, run: () => set(c.due) })),
      ...(ts.length === 1 && pick ? [{ label: 'Pick a date…', run: () => pick(ts[0]) }] : []),
      ...(ts.some((t) => t.due) ? ['separator' as const, { label: ts.length === 1 ? 'Remove due date' : 'Remove due dates', run: () => set(null) }] : []),
    ],
  };
}

/** A session's Labels, or several's: each label, checked where every one of them wears it, which
 *  takes it off them all, else puts it on the ones without it. A label goes by its name, since a
 *  session on another device wears that Mac's labels (actions.rs `label`), and the ones they wear
 *  that `labels` doesn't name come after. None when there's no label to offer: the session's
 *  header makes the first (SessionHeader.tsx `SessionLabels`). */
export function labelsMenu(ss: readonly Session[], labels: readonly Label[], report: Report): MenuGroup | undefined {
  const same = (a: Label, b: Label) => a.name.toLowerCase() === b.name.toLowerCase();
  const worn = ss.flatMap((s) => s.labels ?? []);
  const offered = [...labels, ...worn.filter((w, i) => !labels.some((l) => same(l, w)) && worn.findIndex((x) => same(x, w)) === i)];
  if (ss.length === 0 || offered.length === 0) return undefined;
  const keys = ss.map((s) => s.key);
  const items = offered.map((l) => {
    const all = ss.every((s) => (s.labels ?? []).some((x) => same(x, l)));
    return { label: l.name, checked: all, run: () => void labelAhead(keys, all ? [] : [l], all ? [l.name] : []).catch((e: unknown) => report.error(errorText(e))) };
  });
  return { label: 'Labels', items };
}

/** Labels: each one, checked where the todo wears it, putting it on or taking it off. */
function labelsItems(t: Todo, edit: TodoEdit): MenuSpec {
  const labels = edit.labels;
  if (!labels) return [];
  const items = labels.map((l) => ({
    label: l.name,
    checked: t.labels.includes(l.id),
    run: () => edit.run({ op: 'update', id: t.id, patch: { labels: t.labels.includes(l.id) ? t.labels.filter((x) => x !== l.id) : [...t.labels, l.id] } }),
  }));
  return [{ label: 'Labels', items }];
}

/** Move to project: the projects, the one it's in checked. */
function projectItems(t: Todo, edit: TodoEdit): MenuSpec {
  const projects = edit.projects;
  if (!projects) return [];
  return [{ label: 'Move to project', items: projects.map((p) => ({ label: p, checked: t.project === p, run: () => edit.run({ op: 'update', id: t.id, patch: { project: p } }) })) }];
}

/** Archive todo, or Unarchive todo once it's archived; for several, any not archived are archived,
 *  and when all are they come out of it. `archive` does it where that does more (the main
 *  window's undo), else `edit`. */
function archiveItems(ts: Todo[], edit: TodoEdit | undefined, archive: ((archived: boolean) => void) | undefined): MenuSpec {
  const on = ts.some((t) => !t.archivedAt);
  const changing = ts.filter((t) => !t.archivedAt === on);
  const run = archive ?? (edit && ((archived: boolean) => changing.forEach((t) => edit.run({ op: 'update', id: t.id, patch: { archived } }))));
  if (!run) return [];
  const what = ts.length === 1 ? 'todo' : count(changing.length, 'todo');
  return [{ label: `${on ? 'Archive' : 'Unarchive'} ${what}`, run: () => run(on) }];
}

/** Copy as prompt: the prompt the todos would start a session with, attachments as their paths. */
function copyPromptItem(ts: Todo[], report: Report): MenuAction {
  const what = ts.length > 1 ? 'todos as a prompt' : 'todo as a prompt';
  // The clipboard's handed the prompt while the click is handled, before it's read (clipboard.ts).
  const copy = () =>
    copyText(expandAttachments(todosPrompt(ts))).then(
      () => report.info(`Copied the ${what}.`),
      (e: unknown) => report.error(errorText(e)),
    );
  return { label: 'Copy as prompt', run: () => void copy() };
}

export interface TodoCan {
  report: Report;
  /** Start session…: the quick panel on its prompt. */
  start: () => void;
  /** Its session, the running one else the latest, to open where it lives. */
  session?: { lane: Lane; session: Session; open: () => void };
  /** Shows it in the main window, from the other windows. */
  reveal?: () => void;
  /** Changing its status, waiting, due date, labels and project, as far as the window can. */
  edit?: TodoEdit;
  /** Snooze's times (snooze.ts `todoSnoozeMenu`), where a head shows it that can be too narrow for
   *  its own Snooze (PanelHead.css). */
  snooze?: MenuGroup;
  /** What's on the desktop, as `ref:key`, for Pin to desktop. */
  desktop?: ReadonlySet<string>;
  /** Add to board, and Remove from board on the board it's on. */
  boards?: MenuSpec;
  /** Archive todo and Unarchive todo, where that does more (the main window's undo); else `edit`
   *  does it. */
  archive?: (archived: boolean) => void;
  /** Delete todo, where it can be put back (the main window's undo). */
  remove?: () => void;
}

/** A todo's menu: starting a session for it, opening its session, showing it; its status,
 *  waiting and review; snoozing it, its due date, labels and project; pinning it; copying it; archiving it; deleting
 *  it. */
export function todoMenu(t: Todo, can: TodoCan): MenuSpec {
  const { report, edit } = can;
  const s = can.session;
  return sections(
    [
      { label: 'Start session…', run: can.start },
      ...(s ? [{ label: `Open ${s.session.account}: ${s.session.title.slice(0, 48)}`, run: s.open }] : []),
      ...(can.reveal ? [{ label: revealWords('Todo'), run: can.reveal }] : []),
    ],
    edit ? [...statusItems([t], edit), ...waitingItems([t], edit, report), ...reviewItems([t], edit)] : [],
    [...some(can.snooze), ...(edit ? [dueItem([t], edit), ...labelsItems(t, edit), ...projectItems(t, edit)] : [])],
    can.desktop ? [desktopItem('todo', t.id, can.desktop, report)] : [],
    can.boards ?? [],
    [copyPromptItem([t], report), ...some(copyItem('Copy todo ID', t.id, 'todo ID', report))],
    [...archiveItems([t], edit, can.archive), ...(can.remove ? [{ label: 'Delete todo', run: can.remove }] : [])],
  );
}

/** The menu of several todos picked together: one session for them all; their status, waiting,
 *  review and due date; the boards; copying them; archiving them; deleting them. */
export function todosMenu(ts: Todo[], can: Pick<TodoCan, 'report' | 'start' | 'edit' | 'boards' | 'archive' | 'remove'>): MenuSpec {
  const { report, edit } = can;
  return sections(
    [{ label: `Start one session for ${ts.length} todos…`, run: can.start }],
    edit ? [...statusItems(ts, edit), ...waitingItems(ts, edit, report), ...reviewItems(ts, edit), dueItem(ts, edit)] : [],
    can.boards ?? [],
    [copyPromptItem(ts, report), ...some(copyItem('Copy todo IDs', ts.map((t) => t.id).join(' '), 'todo IDs', report))],
    [...archiveItems(ts, edit, can.archive), ...(can.remove ? [{ label: `Delete ${ts.length} todos`, run: can.remove }] : [])],
  );
}

export interface ScheduleCan {
  report: Report;
  /** Run now: as its time coming would, paused or not, but not while the shell commands an agent
   *  gave it wait for you (`commandAsk`). */
  run: () => void;
  /** Edit…: the dialog that changes it. */
  edit: () => void;
  pause: (paused: boolean) => void;
  remove: () => void;
}

/** A schedule's menu, in its row and on its panel's ⋯: running it now, changing it, pausing or
 *  resuming it, copying its id for `codealong schedule`, deleting it. */
export function scheduleMenu(s: Pick<Schedule, 'id' | 'name' | 'paused' | 'commandAsk'>, can: ScheduleCan): MenuSpec {
  return sections(
    [
      ...(s.commandAsk ? [] : [{ label: 'Run now', run: can.run }]),
      { label: 'Edit…', run: can.edit },
      { label: s.paused ? 'Resume' : 'Pause', run: () => can.pause(!s.paused) },
    ],
    [...some(copyItem('Copy schedule ID', s.id, 'schedule ID', can.report))],
    [{ label: 'Delete schedule', run: can.remove }],
  );
}

/** The todo panel's ⋯ menu: what the panel has no control for, and `snooze`, which a narrow panel's
 *  head hasn't room for (PanelHead.css). */
export function todoPanelMenu(t: Todo, can: Pick<TodoCan, 'report' | 'edit' | 'snooze' | 'archive' | 'remove'>): MenuSpec {
  const { report, edit } = can;
  return sections(
    some(can.snooze),
    [...(edit ? projectItems(t, edit) : []), copyPromptItem([t], report), ...some(copyItem('Copy todo ID', t.id, 'todo ID', report))],
    [...archiveItems([t], edit, can.archive), ...(can.remove ? [{ label: 'Delete todo', run: can.remove }] : [])],
  );
}
