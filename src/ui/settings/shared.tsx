// Shared types, option lists, and reusable field controls for Settings panes.

import { useEffect, useRef, useState } from 'react';
import { onQuickShortcut, openAtLogin, pauseQuickShortcut, quickShortcut, setOpenAtLogin, setTerminalAwake, terminalAwake } from '../../api';
import { bare, platform, type Platform } from '../../platform';
import { heldSaid, shortcutFromKey, shortcutLabel, takenFor } from '../../quick';
import { errorText } from '../../report';
import type { AgentMove, AtLogin, Config, NewTerminal, Profile, ShortcutStatus, TmuxUse, WhenBotSignedOut, WhenLimited } from '../../types';
import { Button, CheckBox, cx, Icon } from '../primitives';

export interface PaneProps {
  cfg: Config;
  disabled: boolean;
  onSave: (next: Config) => Promise<boolean>;
}

export const NEW_TERMINALS: { id: NewTerminal; label: string; says: string }[] = [
  { id: 'project', label: 'Tab beside its project', says: 'A tab in the window already showing that worktree, repo or project, or a new window when none does.' },
  { id: 'tab', label: 'Tab in front window', says: 'A tab in the terminal window in front.' },
  { id: 'window', label: 'New window', says: 'A window of its own every time.' },
];

/** When sessions Codealong starts run in tmux, shown in the terminal (`[apps] tmux`), and what
 *  each choice comes to, in the terminal's name. */
export const TMUX_USES: { id: TmuxUse; label: string; says: (terminal: string) => string }[] = [
  { id: 'when-locked', label: 'While locked', says: (t) => `Sessions open in ${t}. While the screen is locked, when ${t} can’t open a terminal, one Codealong starts runs in tmux instead and opens in ${t} once you unlock.` },
  { id: 'always', label: 'Always', says: (t) => `Every session Codealong starts runs in tmux, shown in a tab of ${t} (once you unlock, while the screen is locked). Closing its tab ends it, as before.` },
  { id: 'never', label: 'Never', says: (t) => `Sessions open in ${t} only. While the screen is locked, a start goes to the background or to Codealong where its account can, and otherwise can’t start until you unlock.` },
];

/** What a choice other than Always comes to in a terminal that holds sessions itself (config.rs
 *  `holds_sessions`; launch.rs `host_rule`), tmux installed or not. */
export function heldBy(terminal: string): string {
  return `Sessions open in ${terminal}, which starts them while the screen is locked too and keeps a Background start out of sight itself, so tmux isn’t used. Always runs each in tmux anyway.`;
}

/** What a choice comes to while tmux isn't installed: Always starts nothing in a terminal, and
 *  the others open sessions in the terminal only (launch.rs `host_rule`). */
export function withoutTmux(use: TmuxUse, terminal: string): string {
  const missing = 'tmux isn’t installed (brew install tmux)';
  return use === 'always'
    ? `${missing}, so no session can start in a terminal until it is, or you pick another choice here.`
    : `${missing}, so sessions open in ${terminal} only. While the screen is locked, a start goes to the background or to Codealong where its account can.`;
}

/** How long a command's tab stays once the command ends, in minutes (`[apps]
 *  close_command_tabs_after`, config.rs `CLOSE_COMMAND_TABS_AFTER` the default); 0 keeps it open. */
export const CLOSE_COMMAND_TABS_AFTER = 10;
const CLOSE_COMMAND_TABS: { id: number; label: string }[] = [
  { id: 1, label: '1 minute' },
  { id: 10, label: '10 minutes' },
  { id: 60, label: '1 hour' },
  { id: 0, label: 'Never' },
];

/** The choices, with the file's own wait among them when it says another. */
export function closeCommandTabsOptions(current: number): { id: number; label: string }[] {
  if (CLOSE_COMMAND_TABS.some((o) => o.id === current)) return CLOSE_COMMAND_TABS;
  const waits = [...CLOSE_COMMAND_TABS.filter((o) => o.id > 0), { id: current, label: `${current} minutes` }].sort((a, b) => a.id - b.id);
  return [...waits, ...CLOSE_COMMAND_TABS.filter((o) => o.id === 0)];
}

/** How long a session sits idle before it hibernates, in minutes (`[sessions] hibernate_after`,
 *  hibernate.rs); 0, the default, is off. */
const HIBERNATE: { id: number; label: string }[] = [
  { id: 60, label: '1 hour' },
  { id: 240, label: '4 hours' },
  { id: 1440, label: '1 day' },
  { id: 0, label: 'Never' },
];

/** The choices, with the file's own wait among them when it says another. */
export function hibernateOptions(current: number): { id: number; label: string }[] {
  if (HIBERNATE.some((o) => o.id === current)) return HIBERNATE;
  const waits = [...HIBERNATE.filter((o) => o.id > 0), { id: current, label: `${current} minutes` }].sort((a, b) => a.id - b.id);
  return [...waits, ...HIBERNATE.filter((o) => o.id === 0)];
}

/** How many days the worktree made for a session stays after you mark it done
 *  (`[sessions] keep_done_worktrees`, worktree_sweep.rs), and a finished background job's record
 *  and scratch files after it finished (job_sweep.rs); 0 removes the worktree as it's done. */
const KEEP_DONE_WORKTREES: { id: number; label: string }[] = [
  { id: 0, label: 'At once' },
  { id: 1, label: 'After a day' },
  { id: 3, label: 'After 3 days' },
  { id: 7, label: 'After a week' },
];

/** The choices, with the file's own wait among them when it says another. */
export function keepDoneWorktreesOptions(current: number): { id: number; label: string }[] {
  if (KEEP_DONE_WORKTREES.some((o) => o.id === current)) return KEEP_DONE_WORKTREES;
  return [...KEEP_DONE_WORKTREES, { id: current, label: `After ${current} days` }].sort((a, b) => a.id - b.id);
}

export const WHEN_LIMITED: { id: WhenLimited; label: string; says: string }[] = [
  { id: 'suggest', label: 'Suggest a move', says: 'The session says which account has room, with a button that moves it there to carry on.' },
  { id: 'move', label: 'Move it', says: 'Codealong moves it to the account with room as soon as it stops, and it carries on there: in a new terminal, or as a background job if it was one.' },
];

export const WHEN_BOT_SIGNED_OUT: { id: WhenBotSignedOut; label: string; says: string }[] = [
  { id: 'move', label: 'Move it', says: 'The bot moves itself to another account in its routing group that has room, and carries on there. It asks you first where the only move is to another agent, or to an account that skips permission prompts where it doesn’t.' },
  { id: 'ask', label: 'Ask me first', says: 'Codealong asks you before moving the bot to another account in its routing group that has room.' },
];

export const AGENT_MOVE: { id: AgentMove; label: string; says: string }[] = [
  { id: 'ask', label: 'Ask me first', says: 'Codealong asks you to confirm in the session before moving it to the other account.' },
  { id: 'move', label: 'Move it', says: 'Codealong moves the session once its turn ends without asking, unless the other account skips permission prompts where this session doesn’t, which always asks you first.' },
];


const AT_LOGIN_SAYS: Record<Platform, string> = {
  mac: 'Codealong opens when you log in to this Mac, so your other devices can reach it without your opening it. System Settings › General › Login Items lists it, and can turn it off too.',
  linux: 'Codealong opens when you log in, so your other devices can reach it without your opening it. It’s an entry in ~/.config/autostart, which your desktop starts at login.',
  windows: 'Codealong opens when you sign in to Windows, so your other devices can reach it without your opening it. Task Manager’s Startup apps lists it, and can turn it off too.',
};

/**
 * Settings › General's Open at login. It isn't in config.toml: the system's own login items are
 * where it's kept, and where it can be turned off too, so it's read from there each time Settings
 * opens.
 */
export function OpenAtLoginField() {
  const [state, setState] = useState<AtLogin | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // Read again on focus, as config.toml is above: back from allowing it, or turning it off, in
  // System Settings.
  useEffect(() => {
    let live = true;
    const read = () =>
      openAtLogin()
        .then((s) => live && setState(s))
        .catch((e: unknown) => live && setError(errorText(e)));
    void read();
    window.addEventListener('focus', read);
    return () => {
      live = false;
      window.removeEventListener('focus', read);
    };
  }, []);
  const pick = (on: boolean) => {
    setBusy(true);
    setError(null);
    setOpenAtLogin(on)
      .then(setState)
      .catch((e: unknown) => setError(errorText(e)))
      .finally(() => setBusy(false));
  };
  // Outside the app there's no system to ask.
  if (state === null && !error) return null;
  return (
    <>
      <label className="ca-field ca-settings-check">
        <CheckBox checked={state === 'on' || state === 'approve'} disabled={busy || state === null} onChange={pick} />
        <span>Open at login</span>
        <small>{state === 'approve' ? 'macOS waits for you to allow Codealong in System Settings › General › Login Items.' : AT_LOGIN_SAYS[platform()]}</small>
      </label>
      {error && (
        <p className="ca-form-error" role="alert">
          {error}
        </p>
      )}
    </>
  );
}

/**
 * Settings › General: whether macOS may nap your terminal while other apps' windows cover it
 * (os/naps.rs), where a napped one on a busy Mac took seconds to bring a session's tab forward.
 * It's the terminal's own setting, so it's asked of the system each time, again on focus as Open
 * at login is, and the terminal takes it up only as it opens. Not shown for a terminal macOS
 * doesn't nap (tmux, or off macOS). One terminal's: it's keyed by the terminal where it's shown.
 */
export function KeepAwakeField({ terminal, name, keepsTerminals }: { terminal: string; name: string; keepsTerminals: boolean }) {
  const [awake, setAwake] = useState<boolean | null>(null);
  const [changed, setChanged] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    const read = () =>
      terminalAwake(terminal)
        .then((a) => live && setAwake(a))
        .catch((e: unknown) => live && setError(errorText(e)));
    void read();
    window.addEventListener('focus', read);
    return () => {
      live = false;
      window.removeEventListener('focus', read);
    };
  }, [terminal]);
  const pick = (on: boolean) => {
    setBusy(true);
    setError(null);
    setTerminalAwake(terminal, on)
      .then((a) => {
        setAwake(a);
        setChanged(true);
      })
      .catch((e: unknown) => setError(errorText(e)))
      .finally(() => setBusy(false));
  };
  if (awake === null && !error) return null;
  const reopen = keepsTerminals ? `Quit and reopen ${name} for it to take effect; its terminals keep running.` : `It takes effect the next time ${name} opens.`;
  return (
    <>
      <label className="ca-field ca-settings-check">
        <CheckBox checked={awake === true} disabled={busy || awake === null} onChange={pick} />
        <span>Keep {name} awake behind other windows</span>
        <small>{changed ? reopen : `macOS slows ${name} down while other apps’ windows cover it, and on a busy Mac a session’s tab can then take seconds to come forward. ${reopen}`}</small>
      </label>
      {error && (
        <p className="ca-form-error" role="alert">
          {error}
        </p>
      )}
    </>
  );
}


/** The shortcuts that work in every app, in General's order: `key` is config.toml's, `called`
 *  what another field says when you press this one's keys there. Their defaults are the engine's,
 *  which differ by OS (`ConfigView.defaultShortcuts`). */
export const SHORTCUTS: { which: ShortcutStatus['which']; key: keyof Config['shortcuts']; title: string; name: string; called: string; says: string | Record<Platform, string> }[] = [
  {
    which: 'quick',
    key: 'quick_panel',
    title: 'Quick panel',
    name: 'Quick panel shortcut',
    called: 'the quick panel’s shortcut',
    says: 'Opens from any app, over full-screen ones too: the sessions that need you, a search, and a new session. ⌘N does the same in Codealong.',
  },
  {
    which: 'chat',
    key: 'chat',
    title: 'Chat',
    name: 'Chat shortcut',
    called: 'the chat shortcut',
    says: 'Opens the quick panel set to start a chat of its own, in no project, instead of in a worktree. It still finds sessions as you type.',
  },
  {
    which: 'waiting',
    key: 'waiting',
    title: 'What waits on you',
    name: 'Shortcut for what waits on you',
    called: 'the shortcut for what waits on you',
    says: 'Opens the first session that waits on you, from any app, to answer one after another: in the notch when the bar is docked there, else in a window of its own. Press it again to put it away.',
  },
  {
    which: 'improve',
    key: 'improve',
    title: 'Improve Codealong',
    name: 'Improve Codealong’s shortcut',
    called: 'Improve Codealong’s shortcut',
    says: 'Opens the quick panel on Codealong’s own project with a picture of every Codealong window as it is, to describe what to change: the session improves Codealong itself. The button beside New session does the same.',
  },
  {
    which: 'main',
    key: 'main_window',
    title: 'Codealong’s window',
    name: 'Shortcut for Codealong’s window',
    called: 'the shortcut for Codealong’s window',
    says: {
      mac: 'Brings the Codealong window you were in last to the front, from any app. Press it again there to hide Codealong, as ⌘H does, and go back to the app you were in.',
      linux: 'Brings the Codealong window you were in last to the front, from any app. Press it again there to hide Codealong and go back to the app you were in.',
      windows: 'Brings the Codealong window you were in last to the front, from any app. Press it again there to hide Codealong and go back to the app you were in.',
    },
  },
];

/** The board goes back this far, so searching further finds nothing more (config.rs). */
export const MAX_SEARCH_DAYS = 14;

/** The choices for how far back text search reaches, with a value typed in config.toml too. */
export function dayOptions(current: number): Profile[] {
  const days = [...new Set([0, 1, 3, 7, MAX_SEARCH_DAYS, current])].sort((a, b) => a - b);
  return days.map((d) => ({ id: String(d), name: d === 0 ? 'Off: titles only' : d === 1 ? 'The last day' : `The last ${d} days` }));
}

interface ShortcutFieldProps {
  /** Which of the shortcuts it is, for what the engine says of it. */
  which: ShortcutStatus['which'];
  /** What it's called, for the button's label. */
  name: string;
  /** Its default on this OS, which a button puts back; empty when the engine didn't say. */
  fallback: string;
  value: string;
  /** The other shortcuts, which this one can't be too. */
  others: { value: string; name: string }[];
  onChange: (shortcut: string) => void;
}

/**
 * One of the shortcuts that work in every app: shown the way macOS writes shortcuts, and recorded
 * by pressing it. While it records, the shortcuts are off, so pressing one records it instead of
 * doing what it does. Engine-side problems (a shortcut macOS won't take) show under it, and so
 * does what else on a Mac is known to use the same keys.
 */
export function ShortcutField({ which, name, fallback, value, others, onChange }: ShortcutFieldProps) {
  const [recording, setRecording] = useState(false);
  const [held, setHeld] = useState('');
  const [problem, setProblem] = useState<string | null>(null);
  const [status, setStatus] = useState<ShortcutStatus | null>(null);
  const button = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    void quickShortcut(which).then(setStatus);
    return onQuickShortcut((s) => s.which === which && setStatus(s));
  }, [which]);

  const record = (on: boolean) => {
    setRecording(on);
    setHeld('');
    setProblem(null);
    void pauseQuickShortcut(on);
  };
  // Leaving Settings mid-recording turns the shortcut back on.
  useEffect(() => () => void pauseQuickShortcut(false), []);

  const label = shortcutLabel(value);
  const taken = label ? takenFor(label) : undefined;
  // The engine's word on the shortcut it has, once that's the one saved here.
  const engineError = status && status.shortcut === value.trim() ? status.error : null;

  return (
    <div className="ca-shortcut-field">
      <div className="ca-shortcut-row">
        <button
          ref={button}
          type="button"
          className={cx('ca-shortcut', recording && 'is-recording', !label && 'is-off')}
          aria-label={recording ? 'Press the new shortcut' : `${name}: ${label ?? 'off'}. Press to change.`}
          onClick={() => record(!recording)}
          onBlur={() => recording && record(false)}
          onKeyDown={(e) => {
            if (!recording) return;
            e.preventDefault();
            e.stopPropagation();
            if (e.key === 'Escape' && bare(e)) {
              record(false);
              return;
            }
            const made = shortcutFromKey(e);
            if (!made) {
              setHeld(heldSaid(e));
              return;
            }
            if ('error' in made) {
              setProblem(made.error);
              return;
            }
            const same = others.find((o) => shortcutLabel(made.shortcut) === shortcutLabel(o.value));
            if (same) {
              setProblem(`${shortcutLabel(made.shortcut)} is ${same.name}. Pick another.`);
              return;
            }
            record(false);
            onChange(made.shortcut);
          }}
          onKeyUp={(e) => recording && setHeld(heldSaid(e))}
        >
          {recording ? held || 'Press a shortcut…' : (label ?? 'Off')}
        </button>
        {recording ? (
          <Button variant="ghost" size="sm" onMouseDown={(e) => e.preventDefault()} onClick={() => record(false)}>
            Cancel
          </Button>
        ) : (
          <>
            <Button variant="ghost" size="sm" onClick={() => button.current?.click()}>
              Change
            </Button>
            {label && (
              <Button variant="ghost" size="sm" onClick={() => onChange('')}>
                Turn off
              </Button>
            )}
            {fallback && value !== fallback && others.every((o) => shortcutLabel(fallback) !== shortcutLabel(o.value)) && (
              <Button variant="ghost" size="sm" onClick={() => onChange(fallback)}>
                Use {shortcutLabel(fallback)}
              </Button>
            )}
          </>
        )}
      </div>
      {problem && <p className="ca-form-error">{problem}</p>}
      {!problem && engineError && <p className="ca-form-error">{engineError}</p>}
      {!problem && !engineError && taken && (
        <p className="ca-shortcut-taken">
          <Icon name="alert" size={12} />
          <span>
            {label} is also {taken}, so only one of them will get it. Pick another, or change that one.
          </span>
        </p>
      )}
    </div>
  );
}

/* ---- Fields ---- */

/** A list of short strings, one text field per entry. Each entry saves when you leave it or
 *  press Enter, an emptied one is dropped, and Escape puts back what was there. */
export function ListField({ items, placeholder, addLabel, onChange }: { items: string[]; placeholder: string; addLabel: string; onChange: (items: string[]) => void }) {
  // The rows as typed. A row is added empty and joins `items` once it has text.
  const [rows, setRows] = useState<string[]>(items);
  const [added, setAdded] = useState(false);
  const key = JSON.stringify(items);
  useEffect(() => {
    setRows(items);
    setAdded(false);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- keyed on what the list holds: a new array with the same entries mustn't put back a row being typed
  }, [key]);

  const commit = (next: string[]) => {
    const clean = next.map((r) => r.trim()).filter(Boolean);
    if (JSON.stringify(clean) !== key) onChange(clean);
    else setRows(clean);
  };

  return (
    <div className="ca-list-field">
      {rows.map((r, i) => (
        <div key={i} className="ca-list-row">
          <input
            value={r}
            placeholder={placeholder}
            autoFocus={added && i === rows.length - 1}
            spellCheck={false}
            autoCapitalize="off"
            autoCorrect="off"
            onChange={(e) => setRows(rows.map((x, j) => (j === i ? e.target.value : x)))}
            onBlur={() => commit(rows)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') {
                e.preventDefault();
                e.currentTarget.blur();
              } else if (e.key === 'Escape') {
                e.preventDefault();
                e.stopPropagation();
                setRows(items);
                setAdded(false);
                // Blur after the rows are put back, so the blur doesn't commit the old text.
                requestAnimationFrame(() => (document.activeElement as HTMLElement | null)?.blur());
              }
            }}
          />
          <Button variant="ghost" size="sm" icon="x" aria-label={`Remove ${r || 'entry'}`} title="Remove" onMouseDown={(e) => e.preventDefault()} onClick={() => commit(rows.filter((_, j) => j !== i))} />
        </div>
      ))}
      <div>
        <Button
          variant="ghost"
          size="sm"
          icon="plus"
          onClick={() => {
            setRows([...rows, '']);
            setAdded(true);
          }}
        >
          {addLabel}
        </Button>
      </div>
    </div>
  );
}
