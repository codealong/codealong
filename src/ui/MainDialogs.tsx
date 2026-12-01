// Modal dialogs and background hosts rendered at the root of the main window (App.tsx).

import type { ReactNode } from 'react';
import { showQuick, windowLabel, type Reveal } from '../api';
import { homeOf } from '../lanes';
import { orchestratorOn, startOrchestrator } from '../orchestrators';
import { askWords, type SnoozeAsk } from '../snooze';
import type { Board, DevicesView, Lane, Schedule, Session, TeamFile, Theme } from '../types';
import type { BoardColumn, Rule } from '../boards/model';
import { BoardDialog, ColumnDialog, type BoardDraft } from './BoardDialog';
import { CleanUpDialog } from './CleanUpDialog';
import { CloseIdleDialog } from './CloseIdleDialog';
import { CloseStaleDialog } from './CloseStaleDialog';
import { ListenHost } from './Listening';
import { MeetingsDialog } from './Meetings';
import { PreviewDialog } from './PreviewBits';
import { RenameDialog } from './RenameDialog';
import type { RuleChoices } from './RuleFields';
import { ScheduleDialog } from './ScheduleDialog';
import { SettingsDialog, type SettingsSection } from './SettingsDialog';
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
  theme: Theme;
  now: number;
  settings: { section: SettingsSection; focus: string | null } | null;
  setSettings: (next: { section: SettingsSection; focus: string | null } | null) => void;
  openSettings: (section?: SettingsSection, focus?: string | null) => void;
  closeSettings: () => void;
  editConfig: () => void;
  pickTheme: (t: Theme) => void;
  closeIdle: boolean;
  setCloseIdle: (open: boolean) => void;
  orchestratorAsk: { scopes: (string | null)[] } | null;
  setOrchestratorAsk: (next: { scopes: (string | null)[] } | null) => void;
  closeStale: boolean;
  setCloseStale: (open: boolean) => void;
  setup: boolean;
  setSetup: (open: boolean) => void;
  usageOf: { account: string | null } | null;
  setUsageOf: (next: { account: string | null } | null) => void;
  previewLane: Lane | undefined;
  setPreviewFor: (id: string | null) => void;
  cleaning: Lane[] | null;
  setCleaning: (lanes: Lane[] | null) => void;
  renamed: { lane: Lane; session: Session } | null;
  setRenaming: (key: string | null) => void;
  snoozing: SnoozeAsk | null;
  setSnoozing: (ask: SnoozeAsk | null) => void;
  mergingDialog: ReactNode;
  helpersDialog: ReactNode;
  scheduleEdit: Schedule | null;
  setScheduleEdit: (next: Schedule | null) => void;
  setScheduleId: (id: string) => void;
  boardEdit: { board: { name: string; rule: Rule | null } | null } | null;
  setBoardEdit: (next: null) => void;
  saveBoard: (draft: BoardDraft) => void;
  columnEdit: { column: BoardColumn | null } | null;
  setColumnEdit: (next: null) => void;
  saveColumn: (column: Omit<BoardColumn, 'id'>) => void;
  ruleChoices: RuleChoices;
  meetingsOpen: boolean;
  setMeetingsOpen: (open: boolean) => void;
  reveal: { current: (r: Reveal) => void };
  setToast: (message: string) => void;
}

export function MainDialogs(p: MainDialogsProps) {
  const { board, deviceLanes, devices, current, projectNow, theme, now, settings, setSettings, openSettings, closeSettings, editConfig, pickTheme, closeIdle, setCloseIdle, orchestratorAsk, setOrchestratorAsk, closeStale, setCloseStale, setup, setSetup, usageOf, setUsageOf, previewLane, setPreviewFor, cleaning, setCleaning, renamed, setRenaming, snoozing, setSnoozing, mergingDialog, helpersDialog, scheduleEdit, setScheduleEdit, setScheduleId, boardEdit, setBoardEdit, saveBoard, columnEdit, setColumnEdit, saveColumn, ruleChoices, meetingsOpen, setMeetingsOpen, reveal, setToast } = p;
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
