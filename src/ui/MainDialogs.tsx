// Modal dialogs and background hosts rendered at the root of the main window (App.tsx).

import { useEffect, useMemo, useState, type ReactNode } from 'react';
import { showQuick, windowLabel, type Reveal } from '../api';
import { availableBots } from '../quickBots';
import { homeOf } from '../lanes';
import { useLatest } from '../latest';
import { askWords } from '../snooze';
import type { Board, BotItem, DevicesView, Lane, TeamFile } from '../types';
import type { useBoardEdits } from '../boards/useBoardEdits';
import type { useMainWindowChrome } from '../useMainWindowChrome';
import type { useSchedulesView } from '../useSchedulesView';
import { BoardDialog, ColumnDialog } from './BoardDialog';
import { CleanUpDialog } from './CleanUpDialog';
import { CleanUpListDialog } from './CleanUpListDialog';
import { CloseIdleDialog } from './CloseIdleDialog';
import { CloseStaleDialog } from './CloseStaleDialog';
import { DeleteWorktreeDialog } from './DeleteWorktreeDialog';
import { ListenHost } from './Listening';
import { MeetingsDialog } from './Meetings';
import { PreviewDialog } from './PreviewBits';
import { RenameDialog } from './RenameDialog';
import { ScheduleDialog } from './ScheduleDialog';
import { LinkedBotDialog } from './LinkedBot';
import { BotDialog } from './BotDialog';
import { machineOf } from '../devices';
import { closeBotDialog, isBotPage, isBotThere, useBotDialog } from '../botDialog';
import { BotAttachDialog } from './BotAttach';
import { BotArchiveDialog } from './BotArchive';
import { BotDeleteDialog } from './BotDelete';
import { reportHow, type Report } from '../report';
import { DeleteSessionDialog } from './DeleteSessionDialog';
import { closeSessionDelete, useSessionDelete } from '../sessionDelete';
import { SettingsDialog } from './SettingsDialog';
import { SetupDialog } from './SetupDialog';
import { SnoozeDialog } from './SnoozeDialog';
import { UsageDialog } from './UsageDialog';

/** No worktrees yet, as one list, so Settings doesn't see a new one on every render. */
const NO_LANES: Lane[] = [];
const NO_TEAM_FILES: TeamFile[] = [];

export interface MainDialogsProps {
  board: Board | null;
  deviceLanes: Lane[];
  devices: DevicesView | null;
  current: string;
  projectNow: { current: string };
  now: number;
  chrome: ReturnType<typeof useMainWindowChrome>;
  boardEdits: ReturnType<typeof useBoardEdits>;
  schedView: ReturnType<typeof useSchedulesView>;
  mergingDialog: ReactNode;
  helpersDialog: ReactNode;
  reveal: { current: (r: Reveal) => void };
  report: Report;
}

/** Delete… on a session (sessionDelete.ts): asked first, and what came of it said in a toast. */
function SessionDeleteHost({ board, now, report }: { board: Board | null; now: number; report: Report }) {
  const asked = useSessionDelete();
  if (!asked) return null;
  const hasArchived = Object.values(board?.archivedCounts ?? {}).some((n) => n > 0);
  return (
    <DeleteSessionDialog
      session={asked}
      lanes={board?.lanes}
      schedules={board?.schedules}
      hasArchived={hasArchived}
      now={now}
      onClose={closeSessionDelete}
      onDone={(said) => {
        closeSessionDelete();
        report.info(said);
      }}
    />
  );
}

interface BotPageHostProps {
  board: Board | null;
  devices: DevicesView | null;
  now: number;
  /** What the page is in place of, by name, which its way back goes to. */
  back: string;
  report: Report;
  onShowSchedule: (id: string) => void;
  onShowBot: (id: string) => void;
  onShowSession: (laneId: string, key: string) => void;
}

/** Shows a bot that was just made, its first run in its conversation, once the board has it: it
 *  comes a moment after it's made. Not once you've opened another bot's page meanwhile. */
function useShowMade(bots: readonly BotItem[] | undefined, open: boolean, onShowBot: (id: string) => void): (id: string) => void {
  const [made, setMade] = useState<string | null>(null);
  const show = useLatest(onShowBot);
  const there = !!made && !!bots?.some((b) => b.id === made);
  useEffect(() => {
    if (!made || !(there || open)) return;
    setMade(null);
    if (!open) show.current(made);
  }, [made, there, open, show]);
  return setMade;
}

/** A bot's settings, or a new one's, where something asked for them (botDialog.ts `openBotDialog`):
 *  a page over the list and the panel, which stay as they were under it (App.css). */
export function BotPageHost({ board, devices, now, back, report, onShowSchedule, onShowBot, onShowSession }: BotPageHostProps) {
  const on = useBotDialog();
  const showMade = useShowMade(board?.bots, on !== null, onShowBot);
  if (!isBotPage(on) || !board) return null;
  if (on === 'new') return <BotDialog key="new" page={{ back }} bot={null} onMade={showMade} board={board} devices={devices} now={now} />;
  if ('adding' in on) return <BotDialog key={on.adding.id} page={{ back }} bot={null} adding={on.adding} onMade={() => report.info(`You have a copy of ${on.adding.name}.`)} board={board} devices={devices} now={now} />;
  if (!isBotThere(on)) {
    const { session, lane } = on.of;
    return <BotDialog key={session.key} page={{ back }} bot={null} from={on.of} onMade={() => onShowSession(lane.id, session.key)} board={board} devices={devices} now={now} />;
  }
  const page = { back, onConversation: () => onShowBot(on.id) };
  if (on.id.startsWith('@')) return <LinkedBotDialog key={on.id} page={page} bot={on} board={board} devices={devices} now={now} />;
  // Shared, or its shared instructions settled, it's read again as it was saved.
  const saved = `${on.id} ${on.shared?.version ?? ''} ${on.shared?.passed ?? ''}`;
  return <BotDialog key={saved} page={page} onMoved={report.info} onShowSchedule={onShowSchedule} bot={on} board={board} devices={devices} now={now} />;
}

/** What's asked before a bot is archived or deleted, or a session goes under one (botDialog.ts). */
export function BotDialogHost({ board, devices, report }: { board: Board | null; devices: DevicesView | null; report: Report }) {
  const on = useBotDialog();
  if (!on || !board || isBotPage(on)) return null;
  if ('archiving' in on) {
    return <BotArchiveDialog bot={on.archiving} board={board} machine={machineOf(devices, on.archiving.id)} onClose={closeBotDialog} />;
  }
  if ('deleting' in on) {
    return (
      <BotDeleteDialog
        bot={on.deleting}
        board={board}
        machine={machineOf(devices, on.deleting.id)}
        onBack={closeBotDialog}
        onDone={(said) => {
          closeBotDialog();
          report.info(said);
        }}
      />
    );
  }
  const bot = board.bots?.find((b) => b.id === on.attaching.botId);
  if (!bot) return null;
  return (
    <BotAttachDialog
      bot={bot}
      session={on.attaching.session}
      lane={on.attaching.lane}
      onClose={closeBotDialog}
      onDone={(said) => {
        closeBotDialog();
        report.info(said);
      }}
    />
  );
}

export function MainDialogs(p: MainDialogsProps) {
  const { board, deviceLanes, devices, current, projectNow, now, chrome, boardEdits, schedView, mergingDialog, helpersDialog, reveal, report } = p;
  const saidBy = (message: string, wrong = false) => reportHow(report, message, wrong);
  const { settings, setSettings, openSettings, closeSettings, editConfig, theme, pickTheme, closeIdle, setCloseIdle, closeStale, setCloseStale, cleanUpList, setCleanUpList, setup, setSetup, usageOpen, setUsageOpen, previewFor, setPreviewFor, cleaning, setCleaning, deleting, setDeleting, renaming, setRenaming, snoozing, setSnoozing, meetingsOpen, setMeetingsOpen } = chrome;
  const { boardEdit, setBoardEdit, saveBoard, columnEdit, setColumnEdit, saveColumn, ruleChoices } = boardEdits;
  const { scheduleEdit, setScheduleEdit, setScheduleId } = schedView;
  // The worktree the preview URL sheet is for, as the latest board has it.
  const previewLane = previewFor ? board?.lanes.find((l) => l.id === previewFor) : undefined;
  // The session the rename sheet is for, in its own worktree.
  const renamed = useMemo(() => homeOf([...(board?.lanes ?? []), ...deviceLanes], renaming), [renaming, board, deviceLanes]);
  return (
    <>
      {settings && (
        <SettingsDialog
          section={settings.section}
          onSection={(section) => setSettings({ section, focus: null })}
          focus={settings.focus}
          usage={board?.usage ?? []}
          training={board?.training}
          mcp={board?.mcp}
          accountDefaults={board?.accountDefaults}
          signIns={board?.signIns}
          apps={board?.apps ?? { terminal: 'Terminal', editor: 'Editor' }}
          theme={theme}
          onPickTheme={pickTheme}
          now={now}
          onClose={closeSettings}
          onOpenConfig={editConfig}
          lanes={board?.lanes ?? NO_LANES}
          bots={availableBots(board, devices)}
          devices={devices}
          teamFiles={board?.teamFiles ?? NO_TEAM_FILES}
        />
      )}
      {closeIdle && <CloseIdleDialog onClose={() => setCloseIdle(false)} onDone={report.info} />}
      {closeStale && <CloseStaleDialog onClose={() => setCloseStale(false)} onDone={report.info} />}
      {cleanUpList && <CleanUpListDialog lanes={board?.lanes ?? NO_LANES} now={now} onClose={() => setCleanUpList(false)} onDone={saidBy} />}
      {setup && <SetupDialog onClose={() => setSetup(false)} onDone={saidBy} onSettings={(section) => openSettings(section)} now={now} />}
      {usageOpen && board && (
        <UsageDialog
          board={board}
          devices={devices}
          deviceLanes={deviceLanes}
          now={now}
          onClose={() => setUsageOpen(false)}
          onShowSession={(key) => {
            const lane = homeOf([...board.lanes, ...deviceLanes], key)?.lane;
            if (!lane) return;
            setUsageOpen(false);
            reveal.current({ kind: 'session', laneId: lane.id, key });
          }}
          onAccounts={(account) => {
            setUsageOpen(false);
            openSettings('accounts', account ?? null);
          }}
        />
      )}
      {previewLane && <PreviewDialog lane={previewLane} onClose={() => setPreviewFor(null)} />}
      {cleaning && <CleanUpDialog lanes={cleaning} onClose={() => setCleaning(null)} onDone={saidBy} />}
      {deleting && <DeleteWorktreeDialog lane={deleting} onClose={() => setDeleting(null)} onDone={saidBy} />}
      {renamed && <RenameDialog lane={renamed.lane} session={renamed.session} onClose={() => setRenaming(null)} onFailed={report.error} />}
      {snoozing && <SnoozeDialog ask={snoozing} what={askWords(snoozing, (key) => homeOf([...(board?.lanes ?? []), ...deviceLanes], key)?.session.title)} onClose={() => setSnoozing(null)} onFailed={report.error} />}
      {mergingDialog}
      {helpersDialog}
      <BotDialogHost board={board} devices={devices} report={report} />
      <SessionDeleteHost board={board} now={now} report={report} />
      {scheduleEdit && board && <ScheduleDialog schedule={scheduleEdit} board={board} devices={devices} now={now} onClose={() => setScheduleEdit(null)} onSaved={setScheduleId} />}
      {boardEdit && <BoardDialog board={boardEdit.board} project={current} onSave={saveBoard} onClose={() => setBoardEdit(null)} {...ruleChoices} />}
      {columnEdit && <ColumnDialog column={columnEdit.column} onSave={saveColumn} onClose={() => setColumnEdit(null)} {...ruleChoices} />}
      {meetingsOpen && (
        <MeetingsDialog
          onClose={() => setMeetingsOpen(false)}
          onListen={(meeting) => {
            setMeetingsOpen(false);
            void showQuick({ listen: true, meeting, project: projectNow.current, opener: windowLabel() });
          }}
          onShowSession={(key) => {
            const home = homeOf(board?.lanes ?? [], key);
            if (home) reveal.current({ kind: 'session', laneId: home.lane.id, key });
            return home !== null;
          }}
        />
      )}
      <ListenHost here />
    </>
  );
}
