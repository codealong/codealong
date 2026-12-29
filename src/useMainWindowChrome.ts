// Main-window chrome: native menu event listeners, theme/glass/keys/tool-display syncing,
// focus refresh, window spawning, and modal dialog open states.

import { useCallback, useEffect, useState } from 'react';
import { accountActsOf } from './accountActs';
import { onCheckUpdates, onCleanUpWorktrees, onCloseIdle, onCloseStale, onNewWindow, onSetupMenu, onUsageMenu, onWebsiteMenu, onWindowToast, openProjectWindow, openUrl, refresh, setTheme, setupNeeded, WEBSITE, windowLabel } from './api';
import { useFullScreen, useGlass } from './glass';
import { CODEALONG_REPO } from './improve';
import { useKeysShown } from './keysShown';
import { useLatest } from './latest';
import { useLogo } from './logo';
import { errorText, reportHow } from './report';
import type { SnoozeAsk } from './snooze';
import { useToolDisplaySync } from './toolDisplay';
import type { Board, Lane, Theme } from './types';
import { useTheme } from './ui/ThemeSwitch';
import type { useToasts } from './ui/Toasts';
import { checkedSays, untilChecked } from './ui/Updates';
import { useBarPlace } from './useBarPlace';
import { useSettingsAt } from './useSettingsAt';
import { useZoomReload } from './useZoomReload';

export function useMainWindowChrome(board: Board | null, toasts: ReturnType<typeof useToasts>) {
  const { setToast, track, report } = toasts;

  // Settings, open at a section; at one account when a usage chip opened it. ⌘, comes back to
  // the section you left, as macOS settings do (useSettingsAt.ts).
  const { settings, setSettings, openSettings, closeSettings } = useSettingsAt();
  // File › Close idle sessions… (ui/CloseIdleDialog.tsx), Close stale terminals…
  // (ui/CloseStaleDialog.tsx) and Clean up worktrees… (ui/CleanUpListDialog.tsx).
  const [closeIdle, setCloseIdle] = useState(false);
  const [closeStale, setCloseStale] = useState(false);
  const [cleanUpList, setCleanUpList] = useState(false);
  // Set up Codealong (ui/SetupDialog.tsx): by itself in the main window on a first run, and from
  // the app menu's Set up Codealong… whenever asked.
  const [setup, setSetup] = useState(false);
  // View › Analytics… and the usage bar (ui/UsageDialog.tsx), for one account or all of them.
  const [usageOf, setUsageOf] = useState<{ account: string | null } | null>(null);
  // Your meetings (ui/Meetings.tsx), opened from the window's bar while voice is on.
  const [meetingsOpen, setMeetingsOpen] = useState(false);
  // The worktree whose preview URL is being set (ui/PreviewBits.tsx), by id.
  const [previewFor, setPreviewFor] = useState<string | null>(null);
  // The session being renamed (ui/RenameDialog.tsx), by key.
  const [renaming, setRenaming] = useState<string | null>(null);
  // What Pick a time… in a Snooze menu, in this window or another, asked to snooze
  // (ui/SnoozeDialog.tsx).
  const [snoozing, setSnoozing] = useState<SnoozeAsk | null>(null);
  // The worktrees Clean up worktree… asks about (ui/CleanUpDialog.tsx), and the one Delete
  // worktree… does (ui/DeleteWorktreeDialog.tsx).
  const [cleaning, setCleaning] = useState<Lane[] | null>(null);
  const [deleting, setDeleting] = useState<Lane | null>(null);

  // The app menu's Check for updates…: a toast in the window you asked from says how it goes
  // (ui/Updates.tsx), and Settings stays shut.
  useEffect(
    () =>
      onCheckUpdates(() =>
        void track('Looking for updates…', untilChecked()).then(
          (v) => reportHow(report, checkedSays(v, Date.now()), v.state === 'failed'),
          (e: unknown) => setToast(errorText(e)),
        ),
      ),
    [track, report, setToast],
  );
  useEffect(() => onSetupMenu(() => setSetup(true)), []);
  useEffect(() => {
    if (windowLabel() !== 'main') return;
    // Not saying it failed: the wizard is in the app menu still, and Settings has all it does.
    setupNeeded()
      .then((needed) => needed && setSetup(true))
      .catch(() => {});
  }, []);
  useEffect(() => onUsageMenu(() => setUsageOf({ account: null })), []);
  // Help › Codealong Website opens the website in the browser.
  useEffect(() => onWebsiteMenu(() => void openUrl(WEBSITE).catch((e: unknown) => setToast(errorText(e)))), [setToast]);
  // How something done in the peek a PR's or todo's panel opened went (a send that didn't go,
  // which is back in its box, say: Peek.tsx), as the bar says it for one opened from a pill.
  useEffect(() => onWindowToast((said) => reportHow(report, said.text, said.wrong)), [report]);
  useEffect(() => onCloseIdle(() => setCloseIdle(true)), []);
  useEffect(() => onCloseStale(() => setCloseStale(true)), []);
  useEffect(() => onCleanUpWorktrees(() => setCleanUpList(true)), []);
  useEffect(() => {
    const onFocus = () => void refresh();
    window.addEventListener('focus', onFocus);
    return () => window.removeEventListener('focus', onFocus);
  }, []);

  // The sidebar's GitHub button opens Codealong's repo in the browser.
  const openRepo = useCallback(() => void openUrl(CODEALONG_REPO).catch((e: unknown) => setToast(errorText(e))), [setToast]);

  // ⌘= ⌘- ⌘0 (mainKeys.ts) and View's zoom items zoom every board window, and ⌘R and View › Reload
  // read again what the window shows, usage too (useZoomReload.ts).
  const { zoom, reload } = useZoomReload(board, report);

  // The theme from config.toml, or the one just picked here until the board has it.
  const [pickedTheme, setPickedTheme] = useState<Theme | null>(null);
  const theme = pickedTheme ?? board?.theme ?? 'system';
  const logoStatus = useLogo(board?.logoStatus);
  useTheme(theme);
  const fullScreen = useFullScreen();
  useGlass(!!board?.glass && !fullScreen);
  useKeysShown(board?.showKeys);
  useToolDisplaySync(board?.tools);
  useEffect(() => {
    if (pickedTheme && board?.theme === pickedTheme) setPickedTheme(null);
  }, [board?.theme, pickedTheme]);
  const pickTheme = useCallback(
    (t: Theme) => {
      setPickedTheme(t);
      setTheme(t).catch((e: unknown) => {
        setPickedTheme(null);
        setToast(String(e));
      });
    },
    [setToast],
  );

  // Where the bar shows: floating, docked in the notch, in the menu bar, or off; changed here, from
  // its own menu or from the Window menu. Picking the place it's in turns it off (useBarPlace.ts).
  const { barPlace, pickBarPlace } = useBarPlace(setToast);

  // What the usage bar, its notices and Settings ask for an account (accountActs.ts): each says how
  // it went in a toast.
  const { editConfig, startSignIn, turnOffTraining, fixAccountPrivacy, resetLimits, letExpire, updateCommandLine } = accountActsOf({ report, track });

  const openWindow = useCallback(
    (name: string, another = false) => {
      openProjectWindow(name, another).catch((e: unknown) => setToast(String(e)));
    },
    [setToast],
  );

  return {
    settings,
    setSettings,
    openSettings,
    closeSettings,
    closeIdle,
    setCloseIdle,
    closeStale,
    setCloseStale,
    cleanUpList,
    setCleanUpList,
    setup,
    setSetup,
    usageOf,
    setUsageOf,
    meetingsOpen,
    setMeetingsOpen,
    previewFor,
    setPreviewFor,
    renaming,
    setRenaming,
    snoozing,
    setSnoozing,
    cleaning,
    setCleaning,
    deleting,
    setDeleting,
    openRepo,
    zoom,
    reload,
    theme,
    logoStatus,
    pickTheme,
    barPlace,
    pickBarPlace,
    editConfig,
    startSignIn,
    turnOffTraining,
    fixAccountPrivacy,
    resetLimits,
    letExpire,
    updateCommandLine,
    openWindow,
  };
}

// File › New window (⌘⇧N): one more window on the project this one shows.
export function useNewWindowMenu(current: string, openWindow: (name: string, another?: boolean) => void) {
  const fn = useLatest(() => openWindow(current, true));
  useEffect(() => onNewWindow(() => fn.current()), [fn]);
}
