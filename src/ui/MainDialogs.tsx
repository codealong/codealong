// Modal dialogs and background hosts rendered at the root of the main window (App.tsx).

import { useMemo, type ReactNode } from 'react';
import { showQuick, windowLabel, type Reveal } from '../api';
import { homeOf } from '../lanes';
import { orchestratorOn, startOrchestrator } from '../orchestrators';
import { askWords } from '../snooze';
import type { Board, DevicesView, Lane, TeamFile } from '../types';
import type { useBoardEdits } from '../boards/useBoardEdits';
import type { useMainWindowChrome } from '../useMainWindowChrome';
import type { useSchedulesView } from '../useSchedulesView';
import { BoardDialog, ColumnDialog } from './BoardDialog';
import { CleanUpDialog } from './CleanUpDialog';
import { CloseIdleDialog } from './CloseIdleDialog';
import { CloseStaleDialog } from './CloseStaleDialog';
import { ListenHost } from './Listening';
import { MeetingsDialog } from './Meetings';
import { PreviewDialog } from './PreviewBits';
import { RenameDialog } from './RenameDialog';
import { ScheduleDialog } from './ScheduleDialog';
import { BotDialog } from './BotDialog';
import { useBotDialog } from '../botDialog';
import { SettingsDialog } from './SettingsDialog';
import { SetupDialog } from './SetupDialog';
import { SnoozeDialog } from './SnoozeDialog';
import { StartOrchestratorDialog } from './StartOrchestrator';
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
  setToast: (message: string) => void;
}

/** The Bot dialog, where something asked for it (botDialog.ts `openBotDialog`). */
function BotDialogHost({ board, now }: { board: Board | null; now: number }) {
  const on = useBotDialog();
  return on && board ? <BotDialog key={on === 'new' ? 'new' : on.id} bot={on === 'new' ? null : on} board={board} now={now} /> : null;
}

export function MainDialogs(p: MainDialogsProps) {
  const { board, deviceLanes, devices, current, projectNow, now, chrome, boardEdits, schedView, mergingDialog, helpersDialog, reveal, setToast } = p;
  const { settings, setSettings, openSettings, closeSettings, editConfig, theme, pickTheme, closeIdle, setCloseIdle, orchestratorAsk, setOrchestratorAsk, closeStale, setCloseStale, setup, setSetup, usageOf, setUsageOf, previewFor, setPreviewFor, cleaning, setCleaning, renaming, setRenaming, snoozing, setSnoozing, meetingsOpen, setMeetingsOpen } = chrome;
  const { boardEdit, setBoardEdit, saveBoard, columnEdit, setColumnEdit, saveColumn, ruleChoices } = boardEdits;
  const { scheduleEdit, setScheduleEdit, setScheduleId } = schedView;
  // The worktree the preview URL sheet is for, as the latest board has it.
  const previewLane = previewFor ? board?.lanes.find((l) => l.id === previewFor) : undefined;
  // The session the rename sheet is for, in its own worktree.
  const renamed = useMemo(() => homeOf(board?.lanes ?? [], renaming), [renaming, board]);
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
          signIns={board?.signIns}
          apps={board?.apps ?? { terminal: 'Terminal', editor: 'Editor' }}
          theme={theme}
          onPickTheme={pickTheme}
          now={now}
          onClose={closeSettings}
          onOpenConfig={editConfig}
          lanes={board?.lanes ?? NO_LANES}
          teamFiles={board?.teamFiles ?? NO_TEAM_FILES}
        />
      )}
      {closeIdle && <CloseIdleDialog onClose={() => setCloseIdle(false)} onDone={setToast} />}
      {orchestratorAsk && (
        <StartOrchestratorDialog
          scopes={orchestratorAsk.scopes}
          others={(board?.schedules ?? []).filter((i) => orchestratorOn(i) && i.orchestrates?.project).map((i) => i.orchestrates?.project ?? '')}
          onStart={(project) => startOrchestrator(project)}
          onClose={() => setOrchestratorAsk(null)}
        />
      )}
      {closeStale && <CloseStaleDialog onClose={() => setCloseStale(false)} onDone={setToast} />}
      {setup && <SetupDialog onClose={() => setSetup(false)} onDone={setToast} onSettings={(section) => openSettings(section)} now={now} />}
      {usageOf && board && (
        <UsageDialog
          board={board}
          account={usageOf.account}
          now={now}
          onClose={() => setUsageOf(null)}
          onShowSession={(key) => {
            const lane = board.lanes.find((l) => !l.device && l.sessions.some((s) => s.key === key));
            if (!lane) return;
            setUsageOf(null);
            reveal.current({ kind: 'session', laneId: lane.id, key });
          }}
          onAccounts={(account) => {
            setUsageOf(null);
            openSettings('accounts', account ?? null);
          }}
        />
      )}
      {previewLane && <PreviewDialog lane={previewLane} onClose={() => setPreviewFor(null)} />}
      {cleaning && <CleanUpDialog lanes={cleaning} onClose={() => setCleaning(null)} onDone={setToast} />}
      {renamed && <RenameDialog lane={renamed.lane} session={renamed.session} onClose={() => setRenaming(null)} onFailed={setToast} />}
      {snoozing && <SnoozeDialog ask={snoozing} what={askWords(snoozing, (key) => homeOf([...(board?.lanes ?? []), ...deviceLanes], key)?.session.title)} onClose={() => setSnoozing(null)} onFailed={setToast} />}
      {mergingDialog}
      {helpersDialog}
      <BotDialogHost board={board} now={now} />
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
