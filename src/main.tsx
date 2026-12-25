import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { App } from './App';
import { watchCaret } from './caret';
import { drawNoticesHere } from './notices';
import { platform } from './platform';
import { Bar } from './ui/Bar';
import { Call } from './ui/Call';
import { ListenHost } from './ui/Listening';
import { typeWhatsSaid } from './talk';
import { DesktopLines } from './ui/DesktopLines';
import { DesktopPin } from './ui/DesktopPin';
import { Peek } from './ui/Peek';
import { Quick } from './ui/Quick';
import { Waiting } from './ui/Waiting';
import { WindowFind } from './ui/WindowFind';
import { TerminalWindow } from './ui/terminal/TerminalWindow';
import './styles/app.css';

declare global {
  interface Window {
    /** Set on the floating bar's window before the page loads. */
    __CODEALONG_BAR__?: boolean;
    /** Set on the quick panel's window before the page loads. */
    __CODEALONG_QUICK__?: boolean;
    /** Set on the waiting window before the page loads. */
    __CODEALONG_WAITING__?: boolean;
    /** Set on the floating bar's peek before the page loads. */
    __CODEALONG_PEEK__?: boolean;
    /** Set on the window of a session kept on the desktop before the page loads. */
    __CODEALONG_KEPT__?: boolean;
    /** Set with that on the window a session's side conversation popped out into. */
    __CODEALONG_SIDE__?: boolean;
    /** Set with that on the window a session's terminal popped out into. */
    __CODEALONG_TERMINAL__?: boolean;
    /** Set on the windows of cards pinned to the desktop before the page loads. */
    __CODEALONG_DESKTOP__?: boolean;
    /** Set on the window of lines between cards pinned to the desktop before the page loads. */
    __CODEALONG_LINEAGE__?: boolean;
    /** Set on the window a call is made from before the page loads. */
    __CODEALONG_CALL__?: boolean;
  }
}

// Every window loads this page; the floating bar's shows the bar, its peek's the peek, a session
// kept on the desktop's that session as the peek shows it (or its side conversation, popped out
// into a window of its own), the quick panel's the panel, the
// waiting window what waits on you, a card pinned to the desktop's the card, and the window under
// the cards the lines between them, and the call window's the call, instead of the board.
const isBar = window.__CODEALONG_BAR__ === true;
const isQuick = window.__CODEALONG_QUICK__ === true;
const isWaiting = window.__CODEALONG_WAITING__ === true;
const isKept = window.__CODEALONG_KEPT__ === true;
const isSide = isKept && window.__CODEALONG_SIDE__ === true;
const isTerminal = isKept && window.__CODEALONG_TERMINAL__ === true;
const isPeek = window.__CODEALONG_PEEK__ === true || isKept;
const isDesktop = window.__CODEALONG_DESKTOP__ === true;
const isLineage = window.__CODEALONG_LINEAGE__ === true;
const isCall = window.__CODEALONG_CALL__ === true;
if (isBar) document.documentElement.classList.add('is-bar');
if (isQuick) document.documentElement.classList.add('is-quick');
if (isWaiting) document.documentElement.classList.add('is-waiting');
if (isPeek) document.documentElement.classList.add('is-peek');
if (isDesktop) document.documentElement.classList.add('is-desktop');
if (isLineage) document.documentElement.classList.add('is-lineage');
if (isCall) document.documentElement.classList.add('is-call');
// On Linux the window manager draws a board window's title bar, so the page leaves no room for
// macOS's window buttons (App.css).
if (platform() !== 'mac') document.documentElement.classList.add(platform() === 'linux' ? 'is-linux' : 'is-windows');
// The board's windows draw the notices, at the end of the accounts bar: their own, and those the
// other windows hand on.
if (!isBar && !isQuick && !isWaiting && !isPeek && !isDesktop && !isLineage && !isCall) drawNoticesHere();

// A session's Listen… asked in a window that floats is handed to the main window, which has the
// room for its dialog (ui/Listening.tsx `ListenHost`; the board's windows mount their own).
const floats = isBar || isWaiting || isPeek;
const shows = isBar ? <Bar /> : isQuick ? <Quick /> : isWaiting ? <Waiting /> : isTerminal ? <TerminalWindow /> : isPeek ? <Peek kept={isKept} side={isSide} /> : isDesktop ? <DesktopPin /> : isLineage ? <DesktopLines /> : isCall ? <Call /> : <App />;
// ⌘F finds in the window (ui/WindowFind.tsx): in every one with something to read, but the quick
// panel, whose ⌘F is Send to, and a terminal's, whose text is drawn, not laid out.
const finds = !isQuick && !isTerminal && !isDesktop && !isLineage && !isCall;
createRoot(document.getElementById('root')!).render(
  <StrictMode>
    {finds ? <WindowFind>{shows}</WindowFind> : shows}
    {floats && <ListenHost here={false} />}
  </StrictMode>,
);
// What's said with a key held to talk is typed where this window's caret is (talk.ts).
// The quick panel takes what's said into its box itself, and shows it there as it's heard (Quick.tsx).
if (!isBar && !isQuick && !isDesktop && !isLineage && !isCall) typeWhatsSaid();

watchCaret();

// Right-click shows Codealong's own menus; the webview's (Reload, Back…) doesn't belong in an
// app. Text fields keep theirs, for copy and paste.
document.addEventListener('contextmenu', (e) => {
  if (!(e.target instanceof Element) || !e.target.closest('input, textarea, [contenteditable="true"]')) e.preventDefault();
});
