// The Schedules view's own state in the main window (App.tsx), and what's done to schedules from
// its rows, its panel and its menus: the schedule selected and a session picked in its panel, whose
// panel shows meanwhile; the finished ones folded away; the schedule its dialog makes or changes (ui/ScheduleDialog.tsx); and the schedules the
// harnesses keep themselves, which are read while the view shows. What the view lists is worked
// out in boardLists.ts and schedules.ts; how it's sorted and grouped (its View menu) is kept with
// the other lists' in App.tsx.

import { useEffect, useMemo, useState } from 'react';
import { harnessSchedules, openHarnessLink, peekHide, scheduleOp } from './api';
import { harnessSchedulesIn, scheduleAtWork, scheduleSessions, schedulesIn, sessionItemOf, unreadIn } from './boardLists';
import { showContextMenu } from './contextMenu';
import type { Placed } from './lanes';
import type { ScheduleGroupBy } from './groups';
import { SCHEDULE_KEY, SCHEDULE_SESSION_KEY } from './mainPrefs';
import * as menus from './menus';
import { ALL_PROJECTS } from './quick';
import { errorText, type Report } from './report';
import { blankSchedule, firstSchedule, newScheduleFolder, scheduleListing, scheduleOf, unreadKey, unreadName, type ScheduleSort } from './schedules';
import { textOrNone, useStored } from './stored';
import type { Board, HarnessSchedule, Lane, Schedule, ScheduleItem, UnreadSchedule } from './types';

/** What the window has for it. */
export interface SchedulesViewInput {
  view: string;
  board: Board | null;
  /** The project the window shows, and the list's find. */
  current: string;
  query: string;
  /** Where each session is listed: the views' own, and every one the window has. */
  homes: ReadonlyMap<string, Placed>;
  allHomes: ReadonlyMap<string, Placed>;
  /** The worktree of the row selected, which a new schedule starts in. */
  selectedLane: Lane | null;
  /** How the view lists them (its View menu): sorted, and grouped by project, repo, worktree or
   *  bot, in custom or alphabetical order, with the groups opened past their fold. */
  scheduleSort: ScheduleSort;
  scheduleGroup: ScheduleGroupBy;
  groupOrder?: readonly string[];
  openScheduleGroups: ReadonlySet<string>;
  report: Report;
  setToast: (message: string) => void;
  /** Opens one of a worktree's targets where it lives. */
  open: (lane: Lane, targetId: string | null | undefined) => void;
}

export function useSchedulesView(input: SchedulesViewInput) {
  const { view, board, current, query, homes, allHomes, selectedLane, scheduleSort, scheduleGroup, groupOrder, openScheduleGroups, report, setToast, open } = input;
  // The Schedules view's selected schedule, and the one its dialog makes or changes; and a session
  // picked in its panel, whose panel shows meanwhile. The two selected are kept across launches
  // (mainPrefs.ts `SCHEDULE_KEY`): one that's gone by then is passed over below.
  const [scheduleId, setScheduleId] = useStored(SCHEDULE_KEY, textOrNone, null);
  const [scheduleSession, setScheduleSession] = useStored(SCHEDULE_SESSION_KEY, textOrNone, null);
  // The Schedules view's finished schedules are folded away until asked for.
  const [showFinished, setShowFinished] = useState(false);
  // The schedules the harnesses keep themselves, read while the Schedules view shows: they're read
  // from records and files, not sent with the board.
  const [harnessItems, setHarnessItems] = useState<HarnessSchedule[]>([]);
  const [scheduleEdit, setScheduleEdit] = useState<Schedule | null>(null);
  // The Schedules view's schedules (the project's, as the find narrows them), the one selected (the
  // first it lists, until one is picked), and the session selected under it while it's still listed there.
  const projectSchedules = useMemo(() => schedulesIn(board?.schedules ?? [], board?.lanes ?? [], board?.bots, current, ''), [board?.schedules, board?.lanes, board?.bots, current]);
  // The project's schedules that aren't paused or finished, as the sidebar and the list's title count them.
  const activeCount = projectSchedules.filter((x) => !x.paused && x.finished == null).length;
  const shownSchedules = useMemo(() => schedulesIn(projectSchedules, board?.lanes ?? [], board?.bots, ALL_PROJECTS, query), [projectSchedules, board?.lanes, board?.bots, query]);
  const shownHarnessSchedules = useMemo(() => harnessSchedulesIn(harnessItems, allHomes, board?.lanes ?? [], current, query), [harnessItems, allHomes, board?.lanes, current, query]);
  // A harness's schedule selected, by its key, which no schedule of Codealong's has.
  const selectedHarness: HarnessSchedule | null = shownHarnessSchedules.find((h) => h.key === scheduleId) ?? null;
  // The ones in schedules.json this version can't read (schedules/unread.rs): every project's, and
  // one selected by its key.
  const shownUnread = useMemo(() => unreadIn(board?.unreadSchedules ?? [], query), [board?.unreadSchedules, query]);
  const selectedUnread: UnreadSchedule | null = shownUnread.find((u) => unreadKey(u) === scheduleId) ?? null;
  // As the view lists them (its View menu): sorted, and grouped by project, repo, worktree or
  // bot, the pinned ones first, as the other lists are.
  const scheduleHomes = view === 'schedules' ? allHomes : null;
  const scheduleListed = useMemo(
    () =>
      scheduleListing(shownSchedules, scheduleSort, {
        by: scheduleGroup,
        lanes: board?.lanes ?? [],
        bots: board?.bots,
        order: groupOrder,
        opened: openScheduleGroups,
        whole: !!query,
        // The one picked never folds away, wherever it goes as it's shown from a card, paused, or
        // sorted or found otherwise; nor one with a session at work or waiting on you, which takes
        // a look through every session, so only while Schedules shows.
        awake: (x) => x.id === scheduleId || (!!scheduleHomes && scheduleAtWork(x, scheduleHomes)),
      }),
    [shownSchedules, scheduleSort, scheduleGroup, board?.lanes, board?.bots, groupOrder, openScheduleGroups, query, scheduleId, scheduleHomes],
  );
  const selectedSchedule: ScheduleItem | null = selectedHarness || selectedUnread ? null : (shownSchedules.find((x) => x.id === scheduleId) ?? firstSchedule(scheduleListed));
  // The row selected, by its key in the list (SchedulesView `Entry`), and what it's called.
  const selectedKey = selectedHarness?.key ?? (selectedUnread ? unreadKey(selectedUnread) : selectedSchedule?.id) ?? null;
  const selectedName = selectedHarness?.name ?? (selectedUnread ? unreadName(selectedUnread) : selectedSchedule?.name) ?? '';
  const scheduleSessionShown = !scheduleSession
    ? null
    : selectedHarness
      ? selectedHarness.session === scheduleSession
        ? (allHomes.get(scheduleSession) ?? null)
        : null
      : selectedSchedule
        ? (scheduleSessions(selectedSchedule, allHomes, true).rows.find((p) => p.session.key === scheduleSession) ?? null)
        : null;
  useEffect(() => {
    if (view !== 'schedules') return;
    let live = true;
    const read = () =>
      void harnessSchedules()
        .then((items) => live && setHarnessItems(items))
        // Read again in half a minute; meanwhile the list shows the last it read.
        .catch(() => {});
    read();
    const every = window.setInterval(read, 30_000);
    return () => {
      live = false;
      window.clearInterval(every);
    };
  }, [view]);
  // In the Schedules view, that session is what the window's keys act on, as a row selected in a
  // list is elsewhere (mainKeys.ts): its worktree's shortcuts and a new session's place go by it.
  const scheduleRow = view === 'schedules' && scheduleSessionShown ? sessionItemOf(scheduleSessionShown) : null;

  // What's done to schedules from the view's rows, panel and menus.
  const sessionTitle = (key: string) => (homes.get(key) ?? allHomes.get(key))?.session.title ?? null;
  const scheduleDone = (what: Promise<unknown>) => void what.catch((e: unknown) => setToast(errorText(e)));
  const runSchedule = (x: ScheduleItem) => scheduleDone(scheduleOp({ op: 'run', id: x.id }).then(() => report.info(`“${x.name}” runs in a few seconds.`)));
  // A harness's schedule opens where it lives, by its link, else in its session.
  const openHarness = (h: HarnessSchedule) => {
    const p = h.session ? allHomes.get(h.session) : undefined;
    if (h.link) scheduleDone(openHarnessLink(h.harness, h.link));
    else if (p) open(p.lane, p.session.openTarget);
  };
  // Paused or resumed, a schedule moves to another of the list's sections (schedules.ts
  // `scheduleSections`): the one the panel shows as the first listed, none picked yet (or the one
  // picked, kept from the last launch, gone since), is picked, so the panel and its switch stay on
  // it rather than going on to the next first one.
  const pauseSchedule = (x: ScheduleItem, paused: boolean) => {
    if (scheduleId !== x.id && selectedSchedule?.id === x.id) setScheduleId(x.id);
    scheduleDone(scheduleOp({ op: 'pause', id: x.id, paused }));
  };
  const newSchedule = () => setScheduleEdit(blankSchedule(newScheduleFolder(board?.lanes ?? [], current, selectedLane, board?.pinnedWorktrees ?? [])));
  const scheduleMenu = (x: ScheduleItem, at?: { x: number; y: number }) =>
    void showContextMenu(
      menus.scheduleMenu(x, {
        report,
        run: () => runSchedule(x),
        edit: () => setScheduleEdit(scheduleOf(x)),
        pause: (paused) => pauseSchedule(x, paused),
        remove: () => scheduleDone(scheduleOp({ op: 'remove', id: x.id }).then(() => report.info(`Deleted “${x.name}”.`))),
      }),
      at,
    ).catch((e: unknown) => setToast(String(e)));
  // What a schedule's panel does to it (SchedulePanel.tsx): Run now, its switch, Edit, its
  // menu, and an answer to the shell commands an agent gave it (ScheduleAsk.tsx).
  const panelActs = (x: ScheduleItem | null) => ({
    onRun: () => x && runSchedule(x),
    onPause: (paused: boolean) => x && pauseSchedule(x, paused),
    onEdit: () => x && setScheduleEdit(scheduleOf(x)),
    onMenu: (at?: { x: number; y: number }) => x && scheduleMenu(x, at),
    onAnswer: (allow: boolean) => (x?.commandAsk ? scheduleOp({ op: 'answer', ask: x.commandAsk.id, allow }).catch((e: unknown) => setToast(errorText(e))) : Promise.resolve()),
  });
  // A session picked in a schedule's panel, shown in its place with the way back. The schedule is
  // picked too, so it stays the one shown (and the session with it) where it was only the first
  // listed and another order puts another first. The peek up for it goes first, as from any panel
  // (MainPanel.tsx `showFromPanel`); one that didn't hide goes once the pointer leaves it.
  const showSessionHere = (key: string) => {
    peekHide().catch(() => {});
    setScheduleId(selectedKey);
    setScheduleSession(key);
  };

  return {
    setScheduleId,
    setScheduleSession,
    showFinished,
    setShowFinished,
    scheduleEdit,
    setScheduleEdit,
    projectSchedules,
    activeCount,
    shownSchedules,
    shownHarnessSchedules,
    shownUnread,
    scheduleListed,
    selectedHarness,
    selectedUnread,
    selectedKey,
    selectedName,
    selectedSchedule,
    scheduleSessionShown,
    scheduleRow,
    sessionTitle,
    runSchedule,
    openHarness,
    pauseSchedule,
    newSchedule,
    scheduleMenu,
    panelActs,
    showSessionHere,
  };
}
