// Making a bot, or changing one (bots.ts): its name, its face (the emoji its sessions wear, picked
// for its name as it's named, emblems.rs `suggest_for_bot`, or a robot an account that draws makes
// of it, `Store::of_bot`), whether its schedules wake it (On or Paused, at its top), what it's named by
// (`bot:<slug>`, made from its name for a new one), where its sessions start, on what and with
// which standing prompt (AgentPromptBox.tsx, as a schedule's dialog has it), how long a session of
// it goes on before a new one takes over from its notes, and what it may do. An existing bot's
// dialog has Its work beside that: what wakes it, its notes, its sessions and what came of what
// was sent to it (BotFace.tsx `BotWork`), where its session's panel had a face of its own. The
// engine checks what's saved (bots/mod.rs `check`) and says why it can't be. The schedules that
// wake it are made in Schedules (Wakes a bot).

import { useEffect, useMemo, useRef, useState } from 'react';
import { botEmoji, botOp, getConfig } from '../api';
import { BOT_PREFIX } from '../bots';
import { closeBotDialog } from '../botDialog';
import { tildePath } from '../format';
import { draws, HARNESS_WORD } from '../harness';
import { drawingAccount } from '../setup';
import { laneBranch, laneGroups } from '../quick';
import { scheduleLanes } from '../schedules';
import { useAutoGroupIn, useStartAccounts, useStartGroups } from '../startAccounts';
import type { AccountCfg, Board, Bot, BotItem, Emblem, Harness, StartPlace } from '../types';
import { useLatest } from '../latest';
import { errorText } from '../report';
import { AgentPromptBox } from './AgentPromptBox';
import { BotWork } from './BotFace';
import { FieldPicker } from './FieldPicker';
import type { PickerSection } from './Picker';
import { chatOption, laneSections } from './pickerOptions';
import { Button, CheckBox, Dialog, Icon, Seg, SessionEmblem, Tabs } from './primitives';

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
  return { id: '', slug: '', name: '', prompt: '', folder, account: '', freshAfter: '1d', quiet: true, paused: false, may: { send: true, start: true, wake: false }, createdAt: 0, updatedAt: 0 };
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
  const picture = draft.drawn != null && bot?.face?.picture ? bot.face : null;
  const redrawn = draft.drawn != null && bot?.drawn != null && draft.drawn !== bot.drawn;
  const [tab, setTab] = useState<'settings' | 'work'>('settings');
  const face = useFaceIdeas(draft, setDraft, !bot?.emoji);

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
        <DialogTop bot={bot} tab={tab} onTab={setTab} paused={draft.paused} onPaused={(paused) => setDraft((d) => ({ ...d, paused }))} />
        {tab === 'work' && bot ? (
          <div className="ca-botface ca-botdlg-work">
            <BotWork bot={bot} schedules={board.schedules} now={now} />
          </div>
        ) : (
          <>
        <div className="ca-scheddlg-row">
          <FaceSlot draft={draft} setDraft={setDraft} picture={picture} redrawn={redrawn} face={face} />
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
        <FaceSaid draft={draft} setDraft={setDraft} bot={bot} drawerWord={drawerWord} canDraw={canDraw} redrawn={redrawn} face={face} />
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
            <label className="ca-check" title="Its messages go as yours would: a session that has stopped is resumed for one, and one that skips permission prompts takes one without asking you first. Only you can turn this on.">
              <CheckBox checked={draft.may.send && draft.may.wake} disabled={!draft.may.send} onChange={(wake) => setDraft({ ...draft, may: { ...draft.may, wake } })} />
              <span>May wake sessions</span>
            </label>
          </div>
          <small>Whatever it may do, a bot never merges, reviews or approves a PR, removes a worktree or archives a session.</small>
        </div>
          </>
        )}
      </div>
    </Dialog>
  );
}

/** Its emoji, picked for its name as it's named (emblems.rs `suggest_for_bot`), once the name has
 *  stood still a moment: while it's one picked for it (`picked`: a new bot's, one with none), a new
 *  name picks again; one you typed, or it had, stays. `another` goes on to the next of what was
 *  picked for it, asking for them where nothing has been. */
function useFaceIdeas(draft: Bot, setDraft: (f: (d: Bot) => Bot) => void, picks: boolean) {
  const [picked, setPicked] = useState(picks);
  const [ideas, setIdeas] = useState<string[] | null>(null);
  const [picking, setPicking] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const latest = useLatest(draft);
  const askedFor = useRef('');
  const ask = (): Promise<string[]> => {
    setPicking(true);
    setError(null);
    return botEmoji(latest.current).then(
      (list) => {
        setPicking(false);
        setIdeas(list);
        return list;
      },
      (e: unknown) => {
        setPicking(false);
        setError(`Couldn't pick one: ${errorText(e)} `);
        return [];
      },
    );
  };
  const name = draft.name.trim();
  useEffect(() => {
    if (!picked || draft.drawn != null || !name || name === askedFor.current) return;
    const t = setTimeout(() => {
      askedFor.current = name;
      void ask().then((list) => list[0] && setDraft((d) => ({ ...d, emoji: list[0] })));
    }, NAME_SETTLES_MS);
    return () => clearTimeout(t);
    // `ask` reads the draft as it is then (`latest`).
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [name, picked, draft.drawn]);
  const next = (list: string[]) => {
    const at = list.indexOf(latest.current.emoji ?? '');
    const e = list[(at + 1) % list.length];
    if (e) setDraft((d) => ({ ...d, emoji: e }));
  };
  return {
    picking,
    error,
    typed: () => setPicked(false),
    another: () => {
      setPicked(true);
      if (ideas?.length) next(ideas);
      else void ask().then(next);
    },
  };
}

/** How long a name stands still before an emoji is picked for it. */
const NAME_SETTLES_MS = 700;

type Face = ReturnType<typeof useFaceIdeas>;

/** The dialog's top: Settings and Its work for a bot there is, and whether its schedules wake it. */
function DialogTop({ bot, tab, onTab, paused, onPaused }: { bot: BotItem | null; tab: 'settings' | 'work'; onTab: (t: 'settings' | 'work') => void; paused: boolean; onPaused: (paused: boolean) => void }) {
  return (
    <div className="ca-botdlg-top">
      {bot ? (
        <Tabs
          label="Bot settings"
          idBase="ca-botdlg"
          value={tab}
          onPick={onTab}
          tabs={[
            { id: 'settings', label: 'Settings', title: 'Who it is, where it works and what it may do' },
            { id: 'work', label: 'Its work', count: bot.triggers.length || null, title: 'What wakes it, its notes, its sessions and what came of what was sent to it' },
          ]}
        />
      ) : (
        <span />
      )}
      <Seg
        className="ca-botdlg-state"
        label="Whether its schedules wake it"
        options={[
          { id: 'on', label: 'On', title: 'Its schedules wake it' },
          { id: 'paused', label: 'Paused', title: 'Its schedules are skipped; what you and other sessions write still reaches it' },
        ]}
        value={paused ? 'paused' : 'on'}
        onPick={(v) => onPaused(v === 'paused')}
      />
    </div>
  );
}

/** Its face, first on the name's line: its picture, or the emoji to type, with ↻ for another. */
function FaceSlot({ draft, setDraft, picture, redrawn, face }: { draft: Bot; setDraft: (f: (d: Bot) => Bot) => void; picture: Emblem | null; redrawn: boolean; face: Face }) {
  return (
    <div className="ca-field ca-botdlg-emoji">
      <span>Face</span>
      <span className="ca-botdlg-faceslot">
        {picture ? (
          <SessionEmblem emblem={picture} of={draft.id} size={20} />
        ) : (
          <input
            aria-label="The emoji its sessions show"
            value={draft.emoji ?? ''}
            maxLength={8}
            placeholder={face.picking ? '…' : '🤖'}
            onChange={(e) => {
              face.typed();
              const emoji = e.target.value;
              setDraft((d) => ({ ...d, emoji }));
            }}
          />
        )}
        <button
          type="button"
          className="ca-botdlg-again"
          title={draft.drawn != null ? (picture ? 'Draw another once you save' : 'It’s drawn once you save') : 'Another emoji for its name'}
          aria-label={draft.drawn != null ? 'Draw another' : 'Another emoji'}
          disabled={draft.drawn != null ? !picture || redrawn : face.picking || !draft.name.trim()}
          onClick={() => (draft.drawn != null ? setDraft((d) => ({ ...d, drawn: Date.now() })) : face.another())}
        >
          <Icon name="refresh" size={12} />
        </button>
      </span>
    </div>
  );
}

/** Under the name's line: what picks its face, and the way to the other kind. */
function FaceSaid({ draft, setDraft, bot, drawerWord, canDraw, redrawn, face }: { draft: Bot; setDraft: (f: (d: Bot) => Bot) => void; bot: BotItem | null; drawerWord: string | null; canDraw: boolean; redrawn: boolean; face: Face }) {
  return (
    <small className="ca-botdlg-facesaid">
      {draft.drawn != null ? (
        <>
          {`${drawerWord ?? 'An account that draws'} draws it as a robot from its name and standing prompt, in the style Settings › Appearance has emblems drawn${redrawn ? ': another once you save' : ''}. Its emoji shows until it's there. `}
          <button type="button" className="ca-linkbtn" onClick={() => setDraft((d) => ({ ...d, drawn: null }))}>
            Use its emoji
          </button>
        </>
      ) : (
        <>
          {face.error ?? (face.picking ? 'Picking an emoji for its name… ' : 'Its sessions wear it: an emoji picked for its name, ↻ for another, or type your own. ')}
          {canDraw && (
            <button type="button" className="ca-linkbtn" onClick={() => setDraft((d) => ({ ...d, drawn: bot?.drawn ?? Date.now() }))}>
              {`Have ${drawerWord ?? 'an account that draws'} draw it`}
            </button>
          )}
        </>
      )}
    </small>
  );
}
