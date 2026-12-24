// The main window's toasts: what went wrong with something you did here, or how it went (a click
// puts either away; only the first is marked as wrong), what's still under way once it takes a moment (opens, starts, a start the quick panel made for
// this window), and the way back from an archive or a todo change, yours or a session an agent
// marked done. One shows at a time, in that order. What goes wrong in the background is a notice
// instead (notices.ts).
// A toast is a line in the status bar along the window's foot (StatusBar.tsx `toast`), over the end of
// the account chips' row, beside the notices: floating over the foot, it covered the list's last
// rows, and before that the session panel's message box.
// Its words fit one line there, all of them over it on hover (primitives.tsx `OneLine`), and it
// stays while the pointer is on it.

import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { onAgentDone, onQuickStart } from '../api';
import type { Report } from '../report';
import { cx, Icon, OneLine, StatusGlyph } from './primitives';

/** A change that can be put back, and how. */
export interface UndoToast {
  message: string;
  icon?: string;
  undo: () => void;
}

/** Sessions just archived, for their Undo, which takes them all out of the archive. */
export interface Archived {
  keys: string[];
  /** The session that did it, when an agent marked another done or archived sessions from a command. */
  by?: string;
  /** One's title, which the toast says without `message`. */
  title: string;
  /** What was done besides, when it was marked done: its terminal closed, say. */
  message?: string;
}

/** The session clicking an archive toast opens: the one that ran the command when an agent did it,
 *  else the single session archived (a batch you archived yourself names no single session). */
export function archivedToastTarget(archived: Archived): string | null {
  if (archived.by) return archived.by;
  return archived.keys.length === 1 ? archived.keys[0] : null;
}

/** What a plain toast says, and whether it's that something went wrong. */
export interface Said {
  text: string;
  wrong: boolean;
}

export interface ToastState {
  toast: Said | null;
  /** Says something went wrong; null takes it away. How something went is `report.info`'s. */
  setToast: (message: string | null) => void;
  busy: { id: number; label: string }[];
  /** Shows `label` while `work` takes more than a moment, and gives `work` back. */
  track: <T>(label: string, work: Promise<T>) => Promise<T>;
  /** How the menus say how things went (menus.ts): a toast, and the spinner while something
   *  takes a moment. */
  report: Report;
  archived: Archived | null;
  setArchived: (archived: Archived | null) => void;
  todoUndo: UndoToast | null;
  setTodoUndo: (undo: UndoToast | null) => void;
  /** Which shows, of those up: what went wrong first, then what's under way, then a way back. */
  shown: 'toast' | 'busy' | 'archived' | 'todo' | null;
  /** The pointer is on the toast, which stays until it leaves. */
  setHeld: (held: boolean) => void;
}

/** The main window's toasts. A toast goes after six seconds, a way back after eight, counted
 *  again from when the pointer leaves it. */
export function useToasts(): ToastState {
  const [toast, setSaid] = useState<Said | null>(null);
  const setToast = useCallback((message: string | null) => setSaid(message ? { text: message, wrong: true } : null), []);
  const info = useCallback((message: string) => setSaid(message ? { text: message, wrong: false } : null), []);
  // Opens and starts still waiting on their app: a spinner shows once one takes a moment.
  const [busy, setBusy] = useState<{ id: number; label: string }[]>([]);
  const busySeq = useRef(0);
  const [archived, setArchived] = useState<Archived | null>(null);
  const [todoUndo, setTodoUndo] = useState<UndoToast | null>(null);
  const [held, setHeld] = useState(false);

  const track = useCallback(<T,>(label: string, work: Promise<T>): Promise<T> => {
    const id = ++busySeq.current;
    const timer = window.setTimeout(() => setBusy((b) => [...b, { id, label }]), 300);
    const done = () => {
      window.clearTimeout(timer);
      setBusy((b) => b.filter((x) => x.id !== id));
    };
    work.then(done, done);
    return work;
  }, []);
  const report = useMemo<Report>(() => ({ error: setToast, info, busy: track, undo: setTodoUndo }), [setToast, info, track]);

  useEffect(() => {
    if (!toast || held) return;
    const id = window.setTimeout(() => setToast(null), 6000);
    return () => window.clearTimeout(id);
  }, [toast, held, setToast]);
  useEffect(() => {
    if (!archived || held) return;
    const id = window.setTimeout(() => setArchived(null), 8000);
    return () => window.clearTimeout(id);
  }, [archived, held]);
  useEffect(() => {
    if (!todoUndo || held) return;
    const id = window.setTimeout(() => setTodoUndo(null), 8000);
    return () => window.clearTimeout(id);
  }, [todoUndo, held]);
  const shown = toast ? 'toast' : busy.length > 0 ? 'busy' : archived ? 'archived' : todoUndo ? 'todo' : null;

  // Starts this window asked the quick panel for. A spinner shows while the harness takes the
  // session; then what's next. The new session isn't selected when it shows up: by then you may
  // be reading another, and the panel stays on what you picked. A failed start brings the panel
  // back with what you wrote and why.
  useEffect(() => {
    const timers = new Map<number, number>();
    const off = onQuickStart((e) => {
      if (e.phase === 'begin') {
        timers.set(e.id, window.setTimeout(() => setBusy((b) => [...b, { id: e.id, label: e.label }]), 300));
        return;
      }
      window.clearTimeout(timers.get(e.id));
      timers.delete(e.id);
      setBusy((b) => b.filter((x) => x.id !== e.id));
      if (e.message) info(e.message);
    });
    return () => {
      off();
      timers.forEach((t) => window.clearTimeout(t));
    };
  }, [info]);

  // A session (or batch) an agent marked done or archived from the command (agentdone.rs) leaves
  // the lists with nothing of yours doing it: the toast says which session did, with the way back.
  useEffect(() => onAgentDone((e) => setArchived({ keys: e.keys?.length ? e.keys : [e.key], by: e.by, title: e.title, message: e.message })), []);

  return { toast, setToast, busy, track, report, archived, setArchived, todoUndo, setTodoUndo, shown, setHeld };
}

/** The toast that shows now, as a line in the usage bar. `onUnarchive` puts archived sessions
 *  back, and `onOpenSession` shows the session an archive toast names. */
export function Toasts({
  state,
  onUnarchive,
  onOpenSession,
}: {
  state: ToastState;
  onUnarchive: (archived: Archived) => void;
  onOpenSession?: (key: string) => void;
}) {
  const { toast, setToast, busy, archived: undo, setArchived: setUndo, todoUndo, setTodoUndo, shown, setHeld } = state;
  const target = undo && onOpenSession ? archivedToastTarget(undo) : null;
  return (
    <>
      {shown === 'busy' && (
        <Pill busy setHeld={setHeld}>
          <StatusGlyph status="working" size={14} title="In progress" />
          <Words text={busy[busy.length - 1].label} />
        </Pill>
      )}
      {shown === 'archived' && undo && (
        <Pill setHeld={setHeld}>
          {target && onOpenSession ? (
            <button type="button" className="ca-toast-open" onClick={() => onOpenSession(target)}>
              <Icon name="archive" size={14} />
              <Words text={undo.message || `Archived “${undo.title}”.`} />
            </button>
          ) : (
            <>
              <Icon name="archive" size={14} />
              <Words text={undo.message || `Archived “${undo.title}”.`} />
            </>
          )}
          <button
            type="button"
            className="ca-toast-action"
            onClick={() => {
              onUnarchive(undo);
              setUndo(null);
            }}
          >
            Undo
          </button>
        </Pill>
      )}
      {shown === 'todo' && todoUndo && (
        <Pill setHeld={setHeld}>
          <Icon name={todoUndo.icon ?? 'trash'} size={14} />
          <Words text={todoUndo.message} />
          <button
            type="button"
            className="ca-toast-action"
            onClick={() => {
              todoUndo.undo();
              setTodoUndo(null);
            }}
          >
            Undo
          </button>
        </Pill>
      )}
      {shown === 'toast' && toast && (
        <Pill wrong={toast.wrong} setHeld={setHeld} onClick={() => setToast(null)}>
          <Icon name={toast.wrong ? 'alert' : 'info-circle'} size={14} />
          <Words text={toast.text} />
        </Pill>
      )}
    </>
  );
}

/** One kind of toast's pill. The pointer on it holds the toast, for its words to be read on hover,
 *  through another of the same kind taking its place, which keeps the element and so stays under
 *  the pointer. Taken away for another kind, it can't say the pointer left it, so it lets go as
 *  it goes. */
function Pill({ busy = false, wrong = false, setHeld, onClick, children }: { busy?: boolean; wrong?: boolean; setHeld: (held: boolean) => void; onClick?: () => void; children: ReactNode }) {
  useEffect(() => () => setHeld(false), [setHeld]);
  return (
    <div className={cx('ca-toast', busy && 'is-busy', wrong && 'is-error')} role="status" aria-live={busy ? 'polite' : undefined} onMouseEnter={() => setHeld(true)} onMouseLeave={() => setHeld(false)} onClick={onClick}>
      {children}
    </div>
  );
}

/** A toast's words, on one line: cut short, they're all there under it on hover. */
function Words({ text }: { text: string }) {
  return <OneLine className="ca-toast-text" text={text} />;
}
