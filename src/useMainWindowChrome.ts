// Main-window chrome: native menu event listeners, theme/glass/keys/tool-display syncing,
// focus refresh, window spawning, and modal dialog open states.

import { useCallback, useEffect, useState } from 'react';
import { onCheckUpdates, onCloseIdle, onCloseStale, onNewWindow, onSetupMenu, onUsageMenu, onWebsiteMenu, onWindowToast, openProjectWindow, openUrl, refresh, setTheme, setupNeeded, WEBSITE, windowLabel } from './api';
import { useFullScreen, useGlass } from './glass';
import { CODEALONG_REPO } from './improve';
import { useKeysShown } from './keysShown';
import { useLatest } from './latest';
import { useLogo } from './logo';
import { errorText } from './report';
import type { SnoozeAsk } from './snooze';
import { useToolDisplaySync } from './toolDisplay';
import type { Board, Lane, Theme } from './types';
import { useTheme } from './ui/ThemeSwitch';
import type { useToasts } from './ui/Toasts';
import { checkedSays, untilChecked } from './ui/Updates';

export function useMainWindowChrome(board: Board | null, toasts: ReturnType<typeof useToasts>) {
  const { setToast, track } = toasts;

  const [closeIdle, setCloseIdle] = useState(false);
  const [orchestratorAsk, setOrchestratorAsk] = useState<{ scopes: (string | null)[] } | null>(null);
  const [closeStale, setCloseStale] = useState(false);
  const [setup, setSetup] = useState(false);
  const [usageOf, setUsageOf] = useState<{ account: string | null } | null>(null);
  const [meetingsOpen, setMeetingsOpen] = useState(false);
  const [previewFor, setPreviewFor] = useState<string | null>(null);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [snoozing, setSnoozing] = useState<SnoozeAsk | null>(null);
  const [cleaning, setCleaning] = useState<Lane[] | null>(null);

  useEffect(
    () =>
      onCheckUpdates(() =>
        void track('Looking for updates…', untilChecked()).then(
          (v) => setToast(checkedSays(v, Date.now())),
          (e: unknown) => setToast(errorText(e)),
        ),
      ),
    [track, setToast],
  );
  useEffect(() => onSetupMenu(() => setSetup(true)), []);
  useEffect(() => {
    if (windowLabel() !== 'main') return;
    setupNeeded()
      .then((needed) => needed && setSetup(true))
      .catch(() => {});
  }, []);
  useEffect(() => onUsageMenu(() => setUsageOf({ account: null })), []);
  useEffect(() => onWebsiteMenu(() => void openUrl(WEBSITE).catch((e: unknown) => setToast(errorText(e)))), [setToast]);
  useEffect(() => onWindowToast(setToast), [setToast]);
  useEffect(() => onCloseIdle(() => setCloseIdle(true)), []);
  useEffect(() => onCloseStale(() => setCloseStale(true)), []);
  useEffect(() => {
    const onFocus = () => void refresh();
    window.addEventListener('focus', onFocus);
    return () => window.removeEventListener('focus', onFocus);
  }, []);

  const openRepo = useCallback(() => void openUrl(CODEALONG_REPO).catch((e: unknown) => setToast(errorText(e))), [setToast]);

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

  const openWindow = useCallback(
    (name: string, another = false) => {
      openProjectWindow(name, another).catch((e: unknown) => setToast(String(e)));
    },
    [setToast],
  );

  return {
    closeIdle,
    setCloseIdle,
    orchestratorAsk,
    setOrchestratorAsk,
    closeStale,
    setCloseStale,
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
    openRepo,
    theme,
    logoStatus,
    pickTheme,
    openWindow,
  };
}

/** Wires File › New window (⌘⇧N) to open another window on the project currently shown. */
export function useNewWindowMenu(current: string, openWindow: (name: string, another?: boolean) => void) {
  const fn = useLatest(() => openWindow(current, true));
  useEffect(() => onNewWindow(() => fn.current()), [fn]);
}
