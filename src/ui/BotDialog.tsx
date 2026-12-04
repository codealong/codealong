// Making a bot, or changing one (bots.ts): its name, its face (the emoji its sessions wear, or a
// picture an account that draws makes of it, emblems.rs `Store::of_bot`), what it's named by
// (`bot:<slug>`, made from its name for a new one), where its sessions start, on what and with
// which standing prompt (AgentPromptBox.tsx, as a schedule's dialog has it), how long a session of
// it goes on before a new one takes over from its notes, and what it may do. The engine checks
// what's saved (bots/mod.rs `check`) and says why it can't be. The schedules that wake it are
// made in Schedules (Wakes a bot).

import { useEffect, useMemo, useRef, useState } from 'react';
import { botOp, getConfig } from '../api';
import { BOT_PREFIX } from '../bots';
import { closeBotDialog } from '../botDialog';
import { tildePath } from '../format';
import { draws, HARNESS_WORD } from '../harness';
import { drawingAccount } from '../setup';
import { laneBranch, laneGroups } from '../quick';
import { scheduleLanes } from '../schedules';
import { useAutoGroupIn, useStartAccounts, useStartGroups } from '../startAccounts';
import type { AccountCfg, Board, Bot, BotItem, Harness, StartPlace } from '../types';
import { AgentPromptBox } from './AgentPromptBox';
import { FieldPicker } from './FieldPicker';
import type { PickerSection } from './Picker';
import { chatOption, laneSections } from './pickerOptions';
import { Button, CheckBox, Dialog, Icon, Seg, SessionEmblem } from './primitives';

const FRESH: { id: string; label: string }[] = [
  { id: '12h', label: 'Half a day' },
  { id: '1d', label: 'A day' },
  { id: '3d', label: 'Three days' },
  { id: '7d', label: 'A week' },
  { id: '', label: 'Never' },
];

const PLACES: { id: StartPlace | ''; label: string }[] = [
  { id: '', label: 'Out of sight' },
  { id: 'background', label: 'Background' },
  { id: 'terminal', label: 'Terminal' },
  { id: 'codealong', label: 'In Codealong' },
];

/** A select drawn as the start menus' are. */
function Select<T extends string>({ label, value, options, onPick }: { label: string; value: T; options: { id: T; label: string }[]; onPick: (v: T) => void }) {
  return (
    <div className="ca-start-select">
      <select aria-label={label} value={value} onChange={(e) => onPick(e.target.value as T)}>
        {options.map((o) => (
          <option key={o.id} value={o.id}>
            {o.label}
          </option>
        ))}
      </select>
      <Icon name="chevron-down" size={12} />
    </div>
  );
}

/** A bot as it's saved, from what the windows have of it. */
export function botOfItem(b: BotItem): Bot {
  const { id, slug, name, emoji, drawn, prompt, folder, account, model, effort, place, freshAfter, quiet, paused, may, createdAt, updatedAt, createdBy } = b;
  return { id, slug, name, emoji, drawn, prompt, folder, account, model, effort, place, freshAfter, quiet, paused, may, createdAt, updatedAt, createdBy };
}

/** A new bot's draft, starting in `folder`. */
export function newBot(folder: string): Bot {
  return { id: '', slug: '', name: '', prompt: '', folder, account: '', freshAfter: '1d', quiet: true, paused: false, may: { send: true, start: true }, createdAt: 0, updatedAt: 0 };
}

/** What a name comes to as a slug, as the engine makes one (bots/mod.rs `slug_of`). */
export function slugOf(name: string): string {
  return name
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 40)
    .replace(/-+$/, '');
}

export interface BotDialogProps {
  /** The bot to change, or none for a new one. */
  bot: BotItem | null;
  board: Board;
  now: number;
  /** Where a new one's sessions start: the worktree the window has selected, if any. */
  folder?: string;
}

export function BotDialog({ bot, board, now, folder = '' }: BotDialogProps) {
  const [draft, setDraft] = useState<Bot>(() => (bot ? botOfItem(bot) : newBot(folder)));
  const [slugTouched, setSlugTouched] = useState(!!bot);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const accounts = useStartAccounts();
  const groups = useStartGroups();
  const worktrees = useMemo(() => scheduleLanes(board.lanes), [board.lanes]);
  const worktreeSections = useMemo((): PickerSection[] => {
    const gone = draft.folder && !worktrees.some((l) => l.path === draft.folder) ? [{ key: 'gone', options: [{ id: draft.folder, text: draft.folder, label: tildePath(draft.folder), detail: 'Not on the board', lead: <Icon name="folder" size={12} /> }] }] : [];
    return [{ key: 'none', options: [chatOption('')] }, ...gone, ...laneSections(laneGroups(worktrees, board.pinnedWorktrees ?? []), (l) => l.path)];
  }, [worktrees, board.pinnedWorktrees, draft.folder]);
  const worktree = worktrees.find((l) => l.path === draft.folder);
  const autoGroup = useAutoGroupIn(worktree?.project ?? null);
  const nameRef = useRef<HTMLInputElement>(null);
  useEffect(() => nameRef.current?.focus(), []);
  const slug = slugTouched ? draft.slug : slugOf(draft.name);
  // Drawn by the account that draws emblems (setup.ts `drawingAccount`), named by its harness
  // once the settings are read; a face drawn already stays a choice with none.
  const [drawer, setDrawer] = useState<AccountCfg | null | undefined>(undefined);
  useEffect(() => {
    let live = true;
    // Unread, it says only Drawn, offered while any account here draws.
    getConfig().then(
      (v) => live && setDrawer(drawingAccount(v.config) ?? null),
      () => live && setDrawer(undefined),
    );
    return () => {
      live = false;
    };
  }, []);
  const drawerWord = drawer ? (HARNESS_WORD[drawer.harness as Harness] ?? drawer.harness) : null;
  const canDraw = drawer === undefined ? accounts.some((a) => draws(a.harness)) : !!drawer;
  const faces = [{ id: 'emoji' as const, label: 'Its emoji' }, ...(canDraw || draft.drawn != null ? [{ id: 'drawn' as const, label: drawerWord ? `Drawn by ${drawerWord}` : 'Drawn' }] : [])];
  const picture = draft.drawn != null && bot?.face?.picture ? bot.face : null;
  const redrawn = draft.drawn != null && bot?.drawn != null && draft.drawn !== bot.drawn;

  const save = () => {
    setBusy(true);
    setError(null);
    botOp({ op: 'save', bot: { ...draft, name: draft.name.trim(), slug } }).then(
      () => {
        setBusy(false);
        closeBotDialog();
      },
      (e: unknown) => {
        setBusy(false);
        setError(String(e));
      },
    );
  };

  return (
    <Dialog
      className="ca-scheddlg ca-botdlg"
      title={bot ? 'Bot settings' : 'New bot'}
      lede="An agent Codealong keeps going for you under a name of its own, one session at a time: what's sent to it goes to that session, and once one has gone on long enough a new one takes over from its notes. Schedules wake it; you and other sessions can write to it."
      busy={busy}
      onClose={closeBotDialog}
      onSubmit={save}
      aside={error ? <span className="ca-form-error">{error}</span> : undefined}
      foot={
        <>
          <Button variant="ghost" size="sm" onClick={closeBotDialog}>
            Cancel
          </Button>
          <Button variant="primary" size="sm" type="submit" disabled={busy || !draft.name.trim() || !draft.prompt.trim()}>
            {bot ? 'Save' : 'Make bot'}
          </Button>
        </>
      }
    >
      <div className="ca-dialog-body ca-scheddlg-body">
        <div className="ca-scheddlg-row">
          <label className="ca-field ca-botdlg-emoji">
            <span>Emoji</span>
            <input aria-label="The emoji its sessions show" value={draft.emoji ?? ''} maxLength={8} placeholder="🛡️" onChange={(e) => setDraft({ ...draft, emoji: e.target.value })} />
          </label>
          <label className="ca-field ca-botdlg-name">
            <span>Name</span>
            <input ref={nameRef} value={draft.name} spellCheck={false} placeholder="Security obligations" onChange={(e) => setDraft({ ...draft, name: e.target.value })} />
          </label>
          <label className="ca-field ca-botdlg-slug">
            <span>Named by</span>
            <span className="ca-botdlg-handle">
              <code>{BOT_PREFIX}</code>
              <input
                aria-label="What it's named by in a command or a message"
                value={slug}
                spellCheck={false}
                placeholder="security"
                onChange={(e) => {
                  setSlugTouched(true);
                  setDraft({ ...draft, slug: e.target.value.toLowerCase() });
                }}
              />
            </span>
          </label>
        </div>
        <div className="ca-field ca-botdlg-face">
          <span>Face</span>
          <div className="ca-botdlg-faces">
            <Seg label="Its face" options={faces} value={draft.drawn != null ? 'drawn' : 'emoji'} onPick={(f) => setDraft({ ...draft, drawn: f === 'drawn' ? (bot?.drawn ?? Date.now()) : null })} />
            {picture && <SessionEmblem emblem={picture} of={draft.id} size={20} />}
            {picture && (
              <Button variant="ghost" size="sm" disabled={redrawn} onClick={() => setDraft({ ...draft, drawn: Date.now() })}>
                {redrawn ? 'Drawn again once saved' : 'Draw again'}
              </Button>
            )}
          </div>
          <small>
            {draft.drawn != null
              ? `${drawerWord ?? 'An account that draws'} draws it a picture from its name and standing prompt, as Settings › Appearance has emblems drawn, which its sessions show beside their titles. Its emoji shows until the picture is there.`
              : 'Its sessions show its emoji beside their titles, in place of emblems of their own.'}
          </small>
        </div>
        <div className="ca-scheddlg-row">
          <FieldPicker
            name="Where its sessions start"
            prefix="In"
            sections={worktreeSections}
            value={draft.folder}
            said={worktree ? { label: `${worktree.project} · ${worktree.origin === 'main' ? `${worktree.callsign} (main checkout)` : worktree.callsign}`, detail: laneBranch(worktree) } : undefined}
            none="A chat of its own"
            placeholder="Worktree, branch, repo or project"
            onPick={(folder) => setDraft({ ...draft, folder })}
          />
          <Select label="Where its sessions run" value={(draft.place ?? '') as StartPlace | ''} options={PLACES} onPick={(p) => setDraft({ ...draft, place: p || null })} />
        </div>
        <AgentPromptBox
          accounts={accounts}
          groups={groups}
          autoGroup={autoGroup}
          lanes={board.lanes}
          usage={board.usage}
          now={now}
          account={draft.account}
          model={draft.model ?? ''}
          effort={draft.effort ?? ''}
          prompt={draft.prompt}
          defaultPrompt=""
          label="Its standing prompt"
          hint="Who it is, what it looks after and how: each of its sessions starts from this, before what's sent to it. What a schedule asks of it now goes in that schedule."
          autoTitle="An account with room, picked again whenever a session of it starts."
          onAgent={(account, model, effort) => setDraft({ ...draft, account, model: model || null, effort: effort || null })}
          onPrompt={(prompt) => setDraft({ ...draft, prompt })}
        />
        <div className="ca-field">
          <span>A new session after</span>
          <Select label="How long a session of it goes on" value={draft.freshAfter} options={FRESH.some((f) => f.id === draft.freshAfter) ? FRESH : [...FRESH, { id: draft.freshAfter, label: draft.freshAfter }]} onPick={(freshAfter) => setDraft({ ...draft, freshAfter })} />
          <small>A new one goes on from its notes, told of the one before; never while that one waits on you.</small>
        </div>
        <div className="ca-field">
          <span>Options</span>
          <div className="ca-scheddlg-checks">
            <label className="ca-check" title="Its sessions don't wait on you when they end their turn: only when they ask you something">
              <CheckBox checked={draft.quiet} onChange={(quiet) => setDraft({ ...draft, quiet })} />
              <span>Quiet</span>
            </label>
            <label className="ca-check" title="It may start sessions (codealong start, a helper), each spending usage">
              <CheckBox checked={draft.may.start} onChange={(start) => setDraft({ ...draft, may: { ...draft.may, start } })} />
              <span>May start sessions</span>
            </label>
            <label className="ca-check" title="It may message other sessions (codealong session send)">
              <CheckBox checked={draft.may.send} onChange={(send) => setDraft({ ...draft, may: { ...draft.may, send } })} />
              <span>May message sessions</span>
            </label>
            <label className="ca-check" title="Its schedules are skipped; what you write still reaches it">
              <CheckBox checked={draft.paused} onChange={(paused) => setDraft({ ...draft, paused })} />
              <span>Paused</span>
            </label>
          </div>
          <small>Whatever it may do, a bot never merges, reviews or approves a PR, removes a worktree or archives a session.</small>
        </div>
      </div>
    </Dialog>
  );
}
