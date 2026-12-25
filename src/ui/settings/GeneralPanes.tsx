// General, Appearance, Queue, and Sounds panes for SettingsDialog.

import { useEffect, useRef, useState } from 'react';
import { playSound } from '../../api';
import { decisionsOf, JEV, modelsOf, provider, PROVIDERS } from '../../decisions';
import { draws, drawersSaid } from '../../harness';
import { reorderKey } from '../../mainKeys';
import { keysIn, keysSaid, platform } from '../../platform';
import { ALWAYS_WAITS, queueKinds, WAITS, withKind, type Waits } from '../../queue';
import { errorText } from '../../report';
import type { Config, ConfigView, EmblemKind, EmblemsCfg, Profile, QueueCfg, SoundsCfg, Theme, ToolDisplay } from '../../types';
import { KeyField, useDecisionKeys } from '../DecisionsPane';
import { Button, CheckBox, cx, ReorderHint, Seg, WaitsGlyph } from '../primitives';
import { ProfileSelect } from '../ProfileSelect';
import { THEMES } from '../ThemeSwitch';
import { UpdatesFields } from '../Updates';
import { useSort } from '../useSort';
import { CLOSE_COMMAND_TABS_AFTER, closeCommandTabsOptions, dayOptions, heldBy, KeepAwakeField, ListField, MAX_SEARCH_DAYS, NEW_TERMINALS, OpenAtLoginField, ShortcutField, SHORTCUTS, TMUX_USES, withoutTmux, type PaneProps } from './shared';

export function GeneralPane({ cfg, view, disabled, onSave, now }: PaneProps & { view: ConfigView; now: number }) {
  const searchDays = cfg.search?.days ?? MAX_SEARCH_DAYS;
  const closeCommandTabs = cfg.apps.close_command_tabs_after ?? CLOSE_COMMAND_TABS_AFTER;
  const tmuxUse = cfg.apps.tmux ?? 'when-locked';
  const runIn = cfg.apps.run_in ?? 'codealong';
  const terminalName = view.terminals.find((t) => t.id === cfg.apps.terminal)?.name ?? 'your terminal';
  return (
    <>
      <div className="ca-settings-intro">
        <h3>General</h3>

        <p>Where Codealong looks for repos, which apps it opens things in, and how it keeps up to date.</p>
      </div>
      <fieldset className="ca-settings-fields" disabled={disabled}>
        <div className="ca-field">
          <span>Folders searched for repos</span>
          <ListField items={cfg.scan} placeholder="~/projects" addLabel="Add folder" onChange={(scan) => void onSave({ ...cfg, scan })} />
          <small>Three levels deep. Every repo and worktree found here is on the board; projects group them below.</small>
        </div>
        {SHORTCUTS.map((field) => (
          <div className="ca-field" key={field.which}>
            <span>{field.title}</span>
            <ShortcutField
              which={field.which}
              name={field.name}
              fallback={view.defaultShortcuts?.[field.key] ?? ''}
              value={cfg.shortcuts?.[field.key] ?? view.defaultShortcuts?.[field.key] ?? ''}
              others={SHORTCUTS.filter((o) => o !== field).map((o) => ({ value: cfg.shortcuts?.[o.key] ?? view.defaultShortcuts?.[o.key] ?? '', name: o.called }))}
              onChange={(shortcut) => void onSave({ ...cfg, shortcuts: { ...cfg.shortcuts, [field.key]: shortcut } })}
            />
            <small>{keysIn(typeof field.says === 'string' ? field.says : field.says[platform()])}</small>
          </div>
        ))}
        <label className="ca-field">
          <span>Search what sessions said</span>
          <ProfileSelect value={String(searchDays)} profiles={dayOptions(searchDays)} onChange={(d) => void onSave({ ...cfg, search: { days: Number(d) } })} />
          <small>The quick panel, the main window's filter over its list ({keysSaid('⌥⌘F')}) and <code>codealong sessions find</code> look for your words in the prompts and replies of sessions active this recently, not just in their titles. Tool output is left out. Codealong keeps this text in memory, a few megabytes a week.</small>
        </label>
        <label className="ca-field ca-settings-check">
          <CheckBox checked={cfg.sessions?.show_started ?? false} onChange={(on) => void onSave({ ...cfg, sessions: { ...cfg.sessions, show_started: on } })} />
          <span>Show what the quick panel starts</span>
          <small>{keysIn('A session the quick panel starts in the background or in Codealong comes up in the main window as it starts, rather than only joining the list. The quick panel’s agent menu (⌘O) has the same switch, and ⌥⌘⏎ there does the other for one start.')}</small>
        </label>
        <label className="ca-field">
          <span>Terminal</span>
          <ProfileSelect value={cfg.apps.terminal} profiles={view.terminals} onChange={(terminal) => void onSave({ ...cfg, apps: { ...cfg.apps, terminal } })} />
          <small>
            {cfg.apps.terminal === 'codealong'
              ? 'Where sessions open and new ones start: a terminal of Codealong’s own, in the session’s panel, with its conversation a click away. A folder opened in a terminal gets a window of its own.'
              : 'Where sessions open and new ones start.'}
          </small>
        </label>
        {/* A field of its own for each terminal: what was read or asked for another doesn't land
            on this one's switch, nor does that one's show while this one's is read. */}
        {platform() === 'mac' && cfg.apps.terminal !== 'codealong' && <KeepAwakeField key={cfg.apps.terminal} terminal={cfg.apps.terminal} name={terminalName} keepsTerminals={!!view.holdsSessions?.includes(cfg.apps.terminal)} />}
        {cfg.apps.terminal !== 'codealong' && <div className="ca-field">
          <span>New terminals open as</span>
          <Seg
            className="ca-settings-theme"
            label="New terminals open as"
            options={NEW_TERMINALS}
            value={cfg.apps.new_terminal ?? 'project'}
            onPick={(id) => id !== (cfg.apps.new_terminal ?? 'project') && void onSave({ ...cfg, apps: { ...cfg.apps, new_terminal: id } })}
          />
          <small>
            {cfg.apps.terminal === 'terminal'
              ? 'Terminal can’t open a tab for another app, so new terminals always open as windows there.'
              : NEW_TERMINALS.find((t) => t.id === (cfg.apps.new_terminal ?? 'project'))?.says}
          </small>
        </div>}
        {platform() === 'mac' && (
          <div className="ca-field">
            <span>Run sessions in tmux</span>
            <Seg
              className="ca-settings-theme"
              label="Run sessions in tmux"
              options={TMUX_USES}
              value={tmuxUse}
              onPick={(id) => id !== tmuxUse && void onSave({ ...cfg, apps: { ...cfg.apps, tmux: id } })}
            />
            <small>
              {tmuxUse !== 'always' && view.holdsSessions?.includes(cfg.apps.terminal)
                ? heldBy(terminalName)
                : view.tmuxInstalled === false
                  ? withoutTmux(tmuxUse, terminalName)
                  : TMUX_USES.find((u) => u.id === tmuxUse)?.says(terminalName)}
            </small>
          </div>
        )}
        {/* With Codealong's own terminal for sessions, a session's other terminals are its too. */}
        {cfg.apps.terminal !== 'codealong' && <div className="ca-field">
          <span>Terminals for a session</span>
          <Seg
            className="ca-settings-theme"
            label="Terminals for a session"
            options={[
              { id: 'codealong' as const, label: 'Under the session' },
              { id: 'terminal' as const, label: `In ${terminalName}` },
            ]}
            value={runIn}
            onPick={(id) => id !== runIn && void onSave({ ...cfg, apps: { ...cfg.apps, run_in: id } })}
          />
          <small>
            {keysIn(
              runIn === 'codealong'
                ? `A session’s new terminals (⌃\`), and the commands you run from it or allow its agent to, open in a drawer under its box, in Codealong. Its folder still opens in ${terminalName} from its menu.`
                : `A session’s new terminals (⌃\`), and the commands you run from it or allow its agent to, open in tabs of ${terminalName}.`,
            )}
          </small>
        </div>}
        <div className="ca-field">
          <span>Close a command's tab once it ends</span>
          <Seg
            className="ca-settings-theme"
            label="Close a command's tab once it ends"
            options={closeCommandTabsOptions(closeCommandTabs)}
            value={closeCommandTabs}
            onPick={(id) => id !== closeCommandTabs && void onSave({ ...cfg, apps: { ...cfg.apps, close_command_tabs_after: id } })}
          />
          <small>A tab Codealong opens to run a command (Run on a block, or one an agent asked for) closes this long after the command ends, unless you pressed Return there for a shell. What it printed is kept a week.</small>
        </div>
        <label className="ca-field ca-settings-check">
          <CheckBox checked={cfg.apps.move_pointer ?? false} onChange={(on) => void onSave({ ...cfg, apps: { ...cfg.apps, move_pointer: on } })} />
          <span>Move the pointer to a terminal on another screen</span>
          <small>When a session's terminal comes forward on another screen than the pointer's, Codealong outlines it for a moment. This moves the pointer there too.</small>
        </label>
        <label className="ca-field">
          <span>Editor</span>
          <ProfileSelect value={cfg.apps.editor} profiles={view.editors} onChange={(editor) => void onSave({ ...cfg, apps: { ...cfg.apps, editor } })} />
          <small>Opens a worktree's folder, and config.toml. The Open in menus offer the other editors installed here, and picking one there makes it this.</small>
        </label>
        {(view.browsers?.length ?? 0) > 1 && (
          <label className="ca-field">
            <span>Browser</span>
            <ProfileSelect value={cfg.apps.browser ?? ''} profiles={view.browsers ?? []} onChange={(browser) => void onSave({ ...cfg, apps: { ...cfg.apps, browser } })} />
            <small>Opens links in conversations and PRs when no project or account profile is picked, and puts its profiles first in right-click link menus.</small>
          </label>
        )}
        {(view.asideInstalled || (view.asideProfiles?.length ?? 0) > 0 || cfg.aside?.enabled === false) && (
          <AsideFields cfg={cfg} view={view} onSave={onSave} />
        )}
        <OpenAtLoginField />
        <UpdatesFields cfg={cfg} onSave={(next) => void onSave(next)} now={now} />
      </fieldset>
    </>
  );
}

/** Aside Browser integration (`[aside]`): tracks Aside sessions and links `aside` CLI/MCP tool
 *  calls as child helpers without listing Aside under coding-agent Subscriptions (`[[accounts]]`). */
function AsideFields({ cfg, view, onSave }: { cfg: Config; view: ConfigView; onSave: (next: Config) => Promise<boolean> }) {
  const aside = cfg.aside ?? { enabled: true };
  const exclude = aside.exclude ?? [];
  const profiles = view.asideProfiles ?? [];
  const toggleProfile = (id: number, on: boolean) => {
    const next = on ? exclude.filter((x) => x !== id) : exclude.includes(id) ? exclude : [...exclude, id].sort((a, b) => a - b);
    void onSave({ ...cfg, aside: { ...aside, exclude: next } });
  };
  return (
    <>
      <label className="ca-field ca-settings-check">
        <CheckBox checked={aside.enabled} onChange={(enabled) => void onSave({ ...cfg, aside: { ...aside, enabled } })} />
        <span>Track Aside Browser sessions</span>
        <small>
          Shows Aside sessions on the board, links agent <code>aside</code> calls as helpers, lets you reply or steer from Codealong, and records Aside token usage in Analytics. Run{' '}
          <code>aside settings save-sessions enable</code> to keep ephemeral CLI sessions on disk after they finish.
        </small>
      </label>
      {aside.enabled && profiles.length > 0 && (
        <div className="ca-field">
          <span>Aside profiles</span>
          <div className="ca-settings-calendars">
            {profiles.map((p) => (
              <label key={p.id} className="ca-settings-cal">
                <CheckBox checked={!exclude.includes(p.id)} onChange={(on) => toggleProfile(p.id, on)} />
                <span>{p.email && p.email !== p.name ? `${p.name} · ${p.email}` : p.name}</span>
              </label>
            ))}
          </div>
          <small>Profiles that aren’t ticked are left off the board and out of Analytics.</small>
        </div>
      )}
    </>
  );
}

/** `[appearance]`, and what else is about how Codealong looks: the theme, glass, and session
 *  emblems (`[emblems]`). The zoom is the keys' and the View menu's: Settings saves the whole file,
 *  and a zoom it had read would undo a key pressed since. */
const TOOL_DISPLAYS: { id: ToolDisplay; label: string; says: string }[] = [
  { id: 'folded', label: 'Folded', says: 'Finished turns collapse their tool calls and intermediate updates into one expandable “Worked for …” line, which says how many calls failed. Active turns, questions, artifacts and sent files stay visible.' },
  { id: 'compact', label: 'Compact', says: 'Tool calls collapse into one line saying what they did, under what the agent said it was doing. Intermediate replies stay visible.' },
  { id: 'detailed', label: 'Detailed', says: 'Tool calls show as individual lines, folding runs of three or more while keeping their latest call in view.' },
  { id: 'zen', label: 'Zen', says: 'Shows only your prompts and the agent’s final reply for each turn. Approvals, questions, errors, artifacts and sent files stay visible, and ⌘F still finds hidden steps.' },
];

export function AppearancePane({ cfg, theme, onPickTheme, disabled, onSave }: PaneProps & { theme: Theme; onPickTheme: (t: Theme) => void }) {
  const tools = cfg.appearance.tools ?? 'folded';
  return (
    <>
      <div className="ca-settings-intro">
        <h3>Appearance</h3>
        <p>{keysIn('How Codealong’s windows look, and what each session shows beside its title. ⌘= and ⌘- make the windows bigger and smaller, as View › Zoom in and Zoom out do.')}</p>
      </div>
      <fieldset className="ca-settings-fields" disabled={disabled}>
        <div className="ca-field">
          <span>Theme</span>
          <Seg className="ca-settings-theme" label="Theme" look="text" options={THEMES} value={theme} onPick={(t) => theme !== t && onPickTheme(t)} />
          <small>Every window follows, and so do the window chrome and menus.</small>
        </div>
        {/* Glass is macOS's alone (glass.rs): elsewhere the box would turn on nothing. */}
        {platform() === 'mac' && (
          <label className="ca-field ca-settings-check">
            <CheckBox checked={!!cfg.appearance.glass} onChange={(on) => void onSave({ ...cfg, appearance: { ...cfg.appearance, glass: on } })} />
            <span>Glass</span>
            <small>The main window and the project windows show what’s behind them through macOS’s glass, Liquid Glass from macOS 26 and the sidebar’s blur before it: the title bar, the sidebar and the quick panel’s bar let it through, as the Finder’s do, what sits on it takes its tint, and the bands between a list’s groups are frosted, while the rows, the cards and the panel keep their own ground.</small>
          </label>
        )}
        <label className="ca-field ca-settings-check">
          <CheckBox checked={cfg.appearance.show_keys !== false} onChange={(on) => void onSave({ ...cfg, appearance: { ...cfg.appearance, show_keys: on } })} />
          <span>Always show keyboard shortcuts</span>
          {/* keysIn says chords, not a modifier held alone: Linux and Windows hold Ctrl. */}
          <small>{`Beside the buttons and rows they work, and in the lines under the message box. Off, they show while you hold ${platform() === 'mac' ? '⌘ or ⌃' : 'Ctrl'}, and tooltips and menus say them either way.`}</small>
        </label>
        <div className="ca-field">
          <span>Tool calls in conversations</span>
          <Seg
            className="ca-settings-theme"
            label="Tool calls in conversations"
            options={TOOL_DISPLAYS}
            value={tools}
            onPick={(id) => id !== tools && void onSave({ ...cfg, appearance: { ...cfg.appearance, tools: id } })}
          />
          <small>{keysIn(TOOL_DISPLAYS.find((o) => o.id === tools)?.says ?? '')}</small>
        </div>
        <EmblemsFields cfg={cfg} disabled={disabled} onSave={(next) => void onSave(next)} />
      </fieldset>
    </>
  );
}

/** `[emblems]` when config.toml has none (config.rs `EmblemsCfg`). */
const EMBLEMS_OFF: EmblemsCfg = { kind: 'off', account: '', prompt: '' };

/** How a picture is drawn when you've written nothing (emblems.rs `DRAWN_STYLE`, which a test
 *  holds this to). */
const DRAWN_STYLE = 'Flat colors and a bold, simple shape with a dark outline, centered on a plain white background.';

const EMBLEM_KINDS: { id: EmblemKind; label: string; says: string }[] = [
  { id: 'off', label: 'None', says: 'Sessions show only their titles.' },
  {
    id: 'emoji',
    label: 'Emoji',
    says: 'A decision model picks an emoji for what each session works on, from its title and first prompt, and one the sessions beside it don’t show where another fits nearly as well: the one that may read the session’s project (Settings › Decisions). It needs that model’s API key, and costs a fraction of a cent a session.',
  },
  {
    id: 'drawn',
    label: 'Drawn',
    says: 'An account draws a small picture of one thing that stands for what each session works on, something the sessions beside it don’t show. Each takes a minute or so and an image turn of that account’s usage; the newest sessions are drawn first, one at a time, and show their emoji, if they have one, until then.',
  },
];

/**
 * Session emblems: what each session gets beside its title, for emoji ones the default decision
 * model's key while there's none, and for drawn ones the account that draws them and how, in words of your own. The
 * prompt is saved as you leave its box, as the routing instructions are. Settings › Appearance's,
 * and the setup wizard's (SetupDialog.tsx), which holds what's picked until its Done and passes
 * the accounts you kept that can draw as `drawers`; Settings' are every account turned on whose
 * harness draws.
 */
export function EmblemsFields({ cfg, drawers: canDraw, disabled, onSave }: { cfg: Config; drawers?: string[]; disabled: boolean; onSave: (next: Config) => void }) {
  const emblems = cfg.emblems ?? EMBLEMS_OFF;
  const [prompt, setPrompt] = useState(emblems.prompt);
  useEffect(() => setPrompt(emblems.prompt), [emblems.prompt]);
  const drawers = canDraw ?? cfg.accounts.filter((a) => !a.disabled && draws(a.harness)).map((a) => a.name);
  // The one named while it can draw, else the first that can, as the engine picks (config.rs
  // `drawing_account`).
  const drawer = drawers.find((name) => name === emblems.account) ?? drawers[0];
  const save = (next: Partial<EmblemsCfg>) => onSave({ ...cfg, emblems: { ...emblems, ...next } });
  // Drawn only with an account that draws, or its save would be refused; one already set stays.
  const kinds = EMBLEM_KINDS.filter((k) => k.id !== 'drawn' || drawers.length > 0 || emblems.kind === 'drawn');
  // For emoji, the default model's key's field shows while there's no key, and stays once one was
  // saved in it, saying so.
  const d = decisionsOf(cfg);
  const picker = modelsOf(d).find((m) => m.name === d.default) ?? JEV;
  const pickerProvider = provider(picker.provider) ?? PROVIDERS[0];
  const pickerWord = picker.name === 'jev' ? 'Jev' : picker.name;
  const keys = useDecisionKeys();
  const hasKey = keys == null ? null : !!keys[pickerProvider.id];
  const [keyHere, setKeyHere] = useState(false);
  return (
    <>
      <div className="ca-field">
        <span>Session emblems</span>
        <Seg className="ca-settings-theme" label="Session emblems" options={kinds} value={emblems.kind} onPick={(kind) => kind !== emblems.kind && save({ kind })} />
        <small>
          {EMBLEM_KINDS.find((k) => k.id === emblems.kind)?.says}{' '}
          {drawers.length === 0 && (emblems.kind === 'drawn' ? `No account here can draw them now: add a ${drawersSaid()} account in Settings › Accounts, or turn one on.` : `A ${drawersSaid()} account can draw them instead: add one in Settings › Accounts.`)}
        </small>
      </div>
      {emblems.kind === 'emoji' && (hasKey === false || keyHere) && (
        <KeyField provider={pickerProvider} label={`${pickerWord}’s key`} model={picker.model} saved={`Saved in the keychain: ${pickerWord} picks your sessions’ emoji from now on.`} onChanged={() => setKeyHere(true)} />
      )}
      {emblems.kind === 'drawn' && drawers.length > 1 && (
        <label className="ca-field">
          <span>Drawn by</span>
          <ProfileSelect value={drawer ?? ''} profiles={drawers.map((name) => ({ id: name, name }))} onChange={(account) => save({ account })} />
          <small>
            The account whose usage the pictures spend.
            {(cfg.boundaries ?? []).length > 0 && ' Sessions in a boundary use a drawing account inside that boundary (Settings › Boundaries).'}
          </small>
        </label>
      )}
      {emblems.kind === 'drawn' && (
        <label className="ca-field">
          <span>How they’re drawn</span>
          <textarea rows={3} value={prompt} placeholder={DRAWN_STYLE} disabled={disabled} onChange={(e) => setPrompt(e.target.value)} onBlur={() => prompt.trim() !== emblems.prompt.trim() && save({ prompt: prompt.trim() })} />
          <small>
            Said to {drawer ?? 'the account'} with each session’s title and first prompt: “Pixel art on a 16 by 16 grid, with a dark outline”, say, or “A white silhouette on a rounded tile of one strong color”. A plain white background is made clear. Sessions drawn already keep their pictures.
          </small>
        </label>
      )}
    </>
  );
}

/** Where each OS keeps what opens at login, which can turn it off too (os/login). */

/* ---- Queue ---- */

/** Each kind of what waits on you (queue.ts `WAITS`), as Settings › Queue says it. */
const QUEUE_KIND_WORDS: Record<Waits, { label: string; says: string }> = {
  needs: { label: 'Sessions that need you', says: 'A question, a call to allow, or an error. Always in the queue.' },
  reviews: { label: 'Pull requests waiting on your review', says: 'Open ones that ask for your review on GitHub, but those you snoozed and those Codealong’s agent is still reviewing.' },
  merges: { label: 'Pull requests ready to merge', says: 'Yours that GitHub would merge now, while no session of theirs is at work or waits on you with Merge and done, and you haven’t snoozed them.' },
  due: { label: 'Todos that are due', says: 'Unassigned open todos from the day below, and overdue ones until a session is assigned, or they’re done or snoozed.' },
  unread: { label: 'Sessions whose turn ended', says: 'Their replies are yours to read. Always in the queue.' },
  ready: { label: 'Todos ready to start', says: 'Unassigned, not started and waiting on nothing, in your todo list’s order. They come last, once nothing else waits, and the notch doesn’t count them.' },
};

/** How long before its due date a todo comes due (`[queue] due_within`, in days). */
const DUE_WITHIN: Profile[] = [
  { id: '0', name: 'On its due date' },
  { id: '1', name: 'A day before' },
  { id: '2', name: '2 days before' },
  { id: '3', name: '3 days before' },
  { id: '7', name: 'A week before' },
];

/** Which end of each kind goes first (`[queue] newest_first`). */
const WAIT_ORDER = [
  { id: 'longest', label: 'Longest wait first' },
  { id: 'newest', label: 'Most recent first' },
] as const;

/**
 * Settings › Queue (`[queue]`, config.rs `QueueCfg`): what waits on you, in the order the notch,
 * the waiting window and the main window's panels go through it. The kinds in it are dragged
 * by their grips, or moved with ⌃⌘↑ ⌃⌘↓ there, into your order; a box takes one out, or puts it
 * back where the default order has it (queue.ts `withKind`). The sessions' two are always in it,
 * and the todos ready to start always last, so they're after the list rather than in it. While
 * Settings is searched (`moves` false) none moves: the search can leave some out of sight, and
 * one would move past them unseen.
 */
export function QueuePane({ cfg, disabled, onSave, moves }: PaneProps & { moves: boolean }) {
  const dueWithin = cfg.queue?.due_within ?? 0;
  const kinds = queueKinds(cfg.queue?.order);
  const moving = kinds.filter((k) => k !== 'ready');
  const out = WAITS.filter((k) => !kinds.includes(k));
  const ready = kinds.includes('ready');
  const newest = cfg.queue?.newest_first ?? false;
  const save = (order: readonly Waits[], next: Partial<Omit<QueueCfg, 'order'>> = {}) => void onSave({ ...cfg, queue: { due_within: dueWithin, newest_first: newest, ...next, order: [...queueKinds(order)] } });
  const list = useRef<HTMLDivElement>(null);
  const sort = useSort<Waits>(list, '.ca-queue-kind', 'y', () => {}, (next) => save(ready ? [...next, 'ready'] : next));
  const turn = (k: Waits, on: boolean) => save(on ? withKind(kinds, k) : kinds.filter((x) => x !== k));

  /** A kind's row: one in the list has a grip, then its box, its glyph and name, and what it
   *  is, under a label of their own: the grip is a button, which a label around it would click. */
  const row = (k: Waits, at: number | null) => {
    const on = kinds.includes(k);
    const always = ALWAYS_WAITS.includes(k);
    const words = QUEUE_KIND_WORDS[k];
    const drag = at !== null && moves && moving.length > 1 && !disabled ? sort.sortProps(at, moving) : null;
    return (
      <div key={k} className={cx('ca-field ca-queue-kind', !on && 'is-off', drag?.className)} style={drag?.style} onPointerDown={drag?.onPointerDown} data-kind={k}>
        {at !== null && moves ? (
          <Button
            variant="ghost"
            size="sm"
            icon="grip-vertical"
            className="ca-queue-grip"
            aria-label={`Move ${words.label.toLowerCase()}`}
            title={keysIn('Drag, or ⌃⌘↑ ⌃⌘↓, to move it')}
            disabled={!drag}
            onKeyDown={(e) => {
              const by = reorderKey(e.nativeEvent);
              const to = at + by;
              if (!by || to < 0 || to >= moving.length) return;
              e.preventDefault();
              const next = [...moving];
              [next[at], next[to]] = [next[to], next[at]];
              save(ready ? [...next, 'ready'] : next);
              // The keyboard goes with it: its grip at its new place.
              requestAnimationFrame(() => list.current?.querySelectorAll<HTMLButtonElement>('.ca-queue-grip')[to]?.focus());
            }}
          />
        ) : (
          <span className="ca-queue-grip-room" aria-hidden="true" />
        )}
        <label className="ca-settings-check ca-queue-kind-check">
          <CheckBox checked={on} disabled={always} onChange={(next) => turn(k, next)} />
          <span className="ca-queue-kind-name">
            <WaitsGlyph waits={k} />
            {words.label}
          </span>
          <small>{words.says}</small>
        </label>
      </div>
    );
  };

  return (
    <>
      <div className="ca-settings-intro">
        <h3>Queue</h3>
        <p>What waits on you, in the order the notch, the waiting window and the main window’s panels go through it: Next goes on to what comes after the one you’re on. The notch counts all of it but the todos ready to start, which the waiting window leaves to the notch and Todo.</p>
      </div>
      <fieldset className="ca-settings-fields" disabled={disabled}>
        <div className="ca-field">
          <span>Order</span>
          <Seg
            className="ca-settings-theme"
            label="Order"
            options={WAIT_ORDER}
            value={newest ? 'newest' : 'longest'}
            onPick={(id) => (id === 'newest') !== newest && save(kinds, { newest_first: id === 'newest' })}
          />
          <small>
            {newest
              ? 'Within each kind below, what came to wait on you last goes first, and what comes while you go through the rest is next. Todos keep their own order.'
              : 'Within each kind below, what has waited longest goes first, and what comes to wait joins the end. Todos keep their own order.'}
          </small>
        </div>
        <div className="ca-field">
          <span>In the queue</span>
          <small>
            First to last.{moves && moving.length > 1 && <> <ReorderHint /></>}
          </small>
          <div ref={list} className={cx('ca-queue-kinds', sort.sorting && 'is-sorting')}>
            {moving.map((k, i) => row(k, i))}
          </div>
          {ready && row('ready', null)}
        </div>
        {out.length > 0 && (
          <div className="ca-field">
            <span>Not in the queue</span>
            <small>Turned back on, one goes where it comes by default.</small>
            {out.map((k) => row(k, null))}
          </div>
        )}
        <label className="ca-field">
          <span>Todos come due</span>
          <ProfileSelect value={String(dueWithin)} profiles={DUE_WITHIN} onChange={(id) => save(kinds, { due_within: Number(id) })} />
          <small>How long before its due date an unassigned todo joins what waits on you{kinds.includes('due') ? '' : ', once todos that are due are in the queue'}. One that’s overdue waits until a session is assigned, or it’s done or snoozed.</small>
        </label>
        <p className="ca-settings-lede">A repo that puts its reviews first (Automation) has the pull requests waiting on your review go ahead of all of these, and a session you moved to the top comes first whatever it waits as.</p>
      </fieldset>
    </>
  );
}

/* ---- Sounds ---- */

/** `[sounds]` when config.toml has none (config.rs `SoundsCfg`). */
const SOUNDS_DEFAULT: Required<SoundsCfg> = { needs_you: 'Pop', your_turn: 'Tink', review_requested: '', meeting: 'Glass', volume: 60 };

type SoundKind = 'meeting' | 'needs_you' | 'your_turn' | 'review_requested';

/** What each sound is for (sounds.rs `Kind`), the most urgent first. A meeting's is listed only
 *  with voice on, which is what offers them. */
const SOUND_KINDS: { id: SoundKind; label: string; says: string }[] = [
  { id: 'meeting', label: 'A meeting is about to start', says: 'Codealong offers to take its notes, under the notch and in the main window: the sound is for when you’re looking at another screen.' },
  { id: 'needs_you', label: 'A session needs you', says: 'It asks you something, waits on a call to allow, or stopped with an error.' },
  { id: 'your_turn', label: 'A session’s turn ended', says: 'Its reply is yours to read.' },
  { id: 'review_requested', label: 'A pull request asks for your review', says: 'Someone asked for your review on GitHub.' },
];

/**
 * Settings › Sounds: the sound for each thing that starts to wait on you, with a button to hear
 * it, and how loud they all are (sounds.rs). The volume saves when you let go of it, and plays
 * the first sound there is at it, so you hear what you picked.
 */
export function SoundsPane({ cfg, names, disabled, onSave, onError }: PaneProps & { names: string[]; onError: (e: string) => void }) {
  const sounds = { ...SOUNDS_DEFAULT, ...cfg.sounds };
  const kinds = SOUND_KINDS.filter((k) => k.id !== 'meeting' || cfg.experimental?.voice);
  const [volume, setVolume] = useState(sounds.volume);
  useEffect(() => setVolume(sounds.volume), [sounds.volume]);
  const options: Profile[] = [{ id: '', name: 'None' }, ...names.map((n) => ({ id: n, name: n }))];
  const set = (next: Partial<SoundsCfg>) => void onSave({ ...cfg, sounds: { ...sounds, ...next } });
  const hear = (name: string, at: number) => void playSound(name, at).catch((e: unknown) => onError(errorText(e)));
  const commitVolume = () => {
    if (volume === sounds.volume) return;
    set({ volume });
    const first = kinds.map((k) => sounds[k.id]).find(Boolean);
    if (first && volume > 0) hear(first, volume);
  };
  return (
    <>
      <div className="ca-settings-intro">
        <h3>Sounds</h3>
        <p>A short sound when something starts to wait on you, for when you’re looking somewhere else. The bar’s mark and the notch show it too.</p>
      </div>
      <fieldset className="ca-settings-fields" disabled={disabled}>
        {kinds.map((k) => (
          <div key={k.id} className="ca-field">
            <span>{k.label}</span>
            <div className="ca-settings-sound">
              <ProfileSelect
                value={sounds[k.id]}
                profiles={options}
                onChange={(name) => {
                  set({ [k.id]: name });
                  if (name) hear(name, volume);
                }}
              />
              <Button variant="ghost" size="sm" icon="player-play" disabled={!sounds[k.id]} aria-label={`Play ${sounds[k.id] || 'the sound'}`} title="Play it" onClick={() => hear(sounds[k.id], volume)} />
            </div>
            <small>{k.says}</small>
          </div>
        ))}
        <label className="ca-field">
          <span>Volume</span>
          <div className="ca-settings-sound">
            <input
              type="range"
              className="ca-settings-volume"
              min={0}
              max={100}
              step={5}
              value={volume}
              onChange={(e) => setVolume(Number(e.target.value))}
              onPointerUp={commitVolume}
              onKeyUp={commitVolume}
              onBlur={commitVolume}
            />
            <output className="ca-settings-volume-at">{volume}%</output>
          </div>
          <small>Of this machine’s own volume.</small>
        </label>
        <p className="ca-settings-lede">
          To stay out of the way, nothing sounds for what already waits when Codealong opens, nor for a session that comes back to you within 15 seconds of going back to work (you just sent it something or answered it, so you’re likely watching), nor for a snoozed
          session or the end of a quieted one’s turn. A few at once make one sound, the most urgent’s, and there’s one at most every 10 seconds. Sounds you put in ~/Library/Sounds are listed too.
        </p>
      </fieldset>
    </>
  );
}

