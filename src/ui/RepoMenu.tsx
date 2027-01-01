// Where a session starts, as one menu (⌘T, and ⌘B for the worktrees of the repo it starts in): the
// repos, each with its worktrees and a new one inside it, a general chat, and a folder by its path.
// It was two, the repo's and the worktree's, each answering part of the other's question, for a
// worktree that's nearly always main (asked 2027-01-01). Its chip is QuickBar.tsx's, in the quick
// panel's box and New session's, and its options are pickerOptions.tsx's.

import { useMemo } from 'react';
import { addFolder } from '../api';
import { folderStart, inProject, repoChoices, repoKey, repoWorktrees, type RepoChoice } from '../quick';
import { errorText } from '../report';
import { newWorktreeTitle, noWorktreeWhy } from '../start';
import { useFolderLook } from '../useFolderLook';
import { Picker, type PickerInside, type PickerSection } from './Picker';
import { NEW_WORKTREE, REPO, addsTo, folderMenu, newWorktreeOption, repoMenu, treeAt, worktreesInside } from './pickerOptions';
import { cx } from './primitives';
import type { QuickBarProps } from './QuickBar';

/** What of the box's the menu shows and sets. */
type Box = Pick<
  QuickBarProps,
  | 'board'
  | 'deviceNow'
  | 'current'
  | 'projects'
  | 'listen'
  | 'setPicker'
  | 'refocus'
  | 'lanes'
  | 'allLanes'
  | 'chatLane'
  | 'lane'
  | 'laneId'
  | 'laneIdNow'
  | 'setLaneId'
  | 'repoList'
  | 'repoNow'
  | 'pickProject'
  | 'pinnedWorktrees'
  | 'setAdding'
  | 'addTurn'
  | 'dropAdding'
  | 'setNewWorktree'
  | 'inNewWorktree'
  | 'harnessMakesWorktree'
  | 'codealongMakesWorktree'
  | 'harness'
  | 'placeNow'
  | 'appStart'
  | 'setError'
  | 'projectIcons'
  | 'closePicker'
>;

/** The menu, `opened` with the worktrees of the repo a session starts in listed: they were asked for,
 *  or it starts in another than its main checkout. */
export function RepoMenu(props: Box & { className?: string; opened: boolean }) {
  const {
    board,
    deviceNow,
    current,
    projects,
    listen,
    setPicker,
    refocus,
    lanes,
    allLanes,
    chatLane,
    lane,
    laneId,
    laneIdNow,
    setLaneId,
    repoList,
    repoNow,
    pickProject,
    pinnedWorktrees,
    setAdding,
    addTurn,
    dropAdding,
    setNewWorktree,
    inNewWorktree,
    harnessMakesWorktree,
    codealongMakesWorktree,
    harness,
    placeNow,
    appStart,
    setError,
    projectIcons,
    closePicker,
    className,
    opened,
  } = props;
  const { folderTyped, setFolderTyped, typingFolder, looked } = useFolderLook(deviceNow);

  // The other projects' repos are a pick away too, so a repo needn't be looked for project by project.
  const { otherRepos, worktrees } = useMemo(() => {
    const own = new Set(repoList.map((r) => r.key));
    const others = allLanes.filter((l) => !l.startsChats && !own.has(repoKey(l)));
    return { otherRepos: repoChoices(others, pinnedWorktrees ?? []), worktrees: [...lanes, ...others] };
  }, [allLanes, lanes, repoList, pinnedWorktrees]);

  // Listening makes no worktree, and an app works in the folder it's given.
  const makesTree = !listen && !appStart?.selected;
  const inside = (r: RepoChoice): PickerInside => {
    const w = repoWorktrees(r.lanes, pinnedWorktrees ?? []);
    return worktreesInside(w, w.from && makesTree ? newWorktreeOption(r, newWorktreeTitle(harnessMakesWorktree, placeNow, harness, codealongMakesWorktree), harnessMakesWorktree ? null : noWorktreeWhy(placeNow, harness)) : null);
  };
  const freshTree = inNewWorktree && makesTree;
  const sections: PickerSection[] = typingFolder
    ? folderMenu(looked, current, projects, folderTyped, board?.lanes ?? [])
    : repoMenu({ typed: folderTyped, chat: chatLane, folderStart: deviceNow ? null : folderStart(board?.lanes ?? []), repos: repoList, elsewhere: otherRepos, at: repoNow, tree: lane && treeAt(lane, freshTree), current, inside, icons: projectIcons });
  const startsAt = repoNow && freshTree ? `${NEW_WORKTREE}${repoNow.key}` : (lane?.id ?? null);

  /** Has the panel list the project of a repo or worktree picked in another than it lists: what else
   *  could take a prompt is then that project's. The next open lists the one it did. */
  const goTo = (project: string | undefined) => {
    if (project && !inProject({ project }, current)) pickProject(project, false);
  };

  /** A worktree picked, or a folder typed: added to the project its row says, then picked once the
   *  board has it. */
  const pickWorktree = (id: string) => {
    goTo(worktrees.find((l) => l.id === id)?.project);
    setPicker(null);
    refocus();
    const turn = ++addTurn.current;
    const project = addsTo(id);
    if (project === undefined || !looked) {
      setAdding(null);
      setLaneId(id);
      return;
    }
    const name = looked.name;
    const from = laneId;
    setAdding({ name, from, laneId: null });
    setError(null);
    // The answer picks the folder only while nothing else has been picked since.
    const ours = () => addTurn.current === turn;
    addFolder(looked.typed, project)
      .then((added) => {
        if (!ours()) return;
        if (laneIdNow.current !== from) {
          setAdding(null);
          return;
        }
        setLaneId(added);
        setAdding({ name, from, laneId: added });
      })
      .catch((e: unknown) => {
        if (!ours()) return;
        setAdding(null);
        setError(errorText(e));
      });
  };

  /** Something picked in the repo menu. A repo is where new work starts in it, as the place picked has
   *  it now or later (`lane`), and a new worktree is made from its checkout as the session starts:
   *  over the worktree picked, which it starts in once the account or the place makes none. The repo
   *  it starts in already says the worktree on its line, which picking it keeps. A chat, a worktree,
   *  or a folder to add is just there. */
  const pickPlaceIn = (id: string) => {
    const fresh = id.startsWith(NEW_WORKTREE);
    const key = fresh ? id.slice(NEW_WORKTREE.length) : id.startsWith(REPO) ? id.slice(REPO.length) : null;
    const r = key === null ? undefined : [...repoList, ...otherRepos].find((x) => x.key === key);
    if (!r) {
      if (!id.startsWith('folder:')) setNewWorktree(false);
      pickWorktree(id);
      return;
    }
    setPicker(null);
    refocus();
    dropAdding();
    const here = r.key === repoNow?.key;
    setNewWorktree(fresh || (here && freshTree));
    if (here && (fresh || laneId === lane?.id)) return;
    goTo(r.project);
    setLaneId(`${REPO}${r.key}`);
  };

  return (
    <Picker
      className={cx(className, !typingFolder && 'is-lines')}
      sections={sections}
      value={startsAt}
      opened={repoNow && opened ? `${REPO}${repoNow.key}` : null}
      placeholder="Repo or worktree"
      empty={typingFolder ? 'Looking for it…' : undefined}
      onPick={pickPlaceIn}
      onFilter={setFolderTyped}
      onClose={closePicker}
    />
  );
}
