// Making a bot, or changing one (bots.ts), on a page in place of the list and the panel (botDialog.ts,
// MainDialogs.tsx `BotPageHost`): its name, its face (the emoji its sessions wear, or a
// robot an account that draws makes of it: BotFacePicker.tsx), what it's named by
// (`bot:<slug>`, made from its name for a new one), where its sessions start, on what and with
// which standing prompt (AgentPromptBox.tsx, as a schedule's dialog has it), how long a session of
// it goes on before a new one takes over from its notes, what it keeps watch over as an
// orchestrator does (useBotWatch.ts), and what it may do. An existing bot's page has Team beside
// that, whether its project's team can ask it, and Its work: what wakes it, with Pause its schedules (what you and other
// sessions write still reaches it), its notes, its sessions and what came of what was sent to it
// (BotFace.tsx `BotWork`), where its session's panel had a face of its own, each schedule a click
// from Schedules. The engine checks what's saved (bots/mod.rs `check`) and says why it can't be.
// The schedules that wake it are made in Schedules (Wakes a bot). A bot on another of your
// machines gets this page too, with that machine's accounts, worktrees and schedules, saved
// there (LinkedBot.tsx). Leaving it with something Save would change asks what becomes of it.

import { useEffect, useMemo, useRef, useState, type Dispatch, type SetStateAction } from 'react';
import { botHome, botMoveStatus, botOp, cancelBotMove } from '../api';
import { BOT_PLACES as PLACES, BOT_PREFIX, botOfItem, botOfSession, botUnsaved } from '../bots';
import { closeBotDialog, holdBotPage, leaveBotPage, stayOnBotPage, useLeavingBotPage, type BotOfSession } from '../botDialog';
import { tildePath } from '../format';
import { useLatest } from '../latest';
import { laneBranch, laneGroups } from '../quick';
import { scheduleLanes } from '../schedules';
import { useAutoGroupIn, useStartAccounts, useStartGroups } from '../startAccounts';
import { deviceLabel } from '../devices';
import type { Board, Bot, BotHomePlan, BotItem, DevicesView, Lane, PendingMove, StartPlace } from '../types';
import type { LinkedSettings } from './LinkedBot';
import { AgentPromptBox } from './AgentPromptBox';
import { BotDeleteDialog } from './BotDelete';
import { BotWork, type BotPause } from './BotFace';
import { FaceButton, useBotFace } from './BotFacePicker';
import { FieldPicker } from './FieldPicker';
import type { PickerSection } from './Picker';
import { chatOption, laneSections } from './pickerOptions';
import { Button, CheckBox, Dialog, Icon, Select, Tabs } from './primitives';
import { useBotWatch } from './useBotWatch';

// Each says what it is, with no label beside it.
const FRESH: { id: string; label: string }[] = [
  { id: '', label: 'One session, compacted as it fills' },
  { id: '12h', label: 'New session after half a day' },
  { id: '1d', label: 'New session after a day' },
  { id: '3d', label: 'New session after three days' },
  { id: '7d', label: 'New session after a week' },
];

/** What a bot never does, whatever it may: said with what it may. */
const NEVER = 'Whatever it may do, a bot never reviews or approves a PR, removes a worktree or archives a session, and merges a PR only on your pick.';

/** What a bot is, over a new one's settings. */
const NEW_BOT_LEDE = "An agent with a name of its own that keeps one session going for you, woken by its schedules and by what's sent to it. Or just start a session and ask it to make the bot you want.";

/** What keeping watch is, said where it's picked. */
const WATCH = "What it keeps watch over for you, as an orchestrator: it's woken when something there needs a look (a session newly waiting on you, a PR of yours waiting with no session told of it, two agents in one worktree), at most every 15 minutes, and tags and suggests replies for what waits on you. One bot keeps watch over a project: one another bot keeps watch over now is taken from it.";


/** A new bot's draft, starting in `folder`. */
export function newBot(folder: string): Bot {
  return { id: '', slug: '', name: '', prompt: '', folder, account: '', freshAfter: '', quiet: true, paused: false, may: { send: true, start: true, wake: false }, createdAt: 0, updatedAt: 0 };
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

/** What a bot's settings offer it: the accounts and routing groups it can start on, the worktrees
 *  it can start in (with the one `folder` names), what Auto starts from in that one, and where its
 *  helpers can run (none to pick from while your machines aren't linked and it has no place for
 *  them). This machine's, or, for a bot on another (`linked`), that machine's. */
function useBotChoices(board: Board, devices: DevicesView | null | undefined, draft: Bot, linked: LinkedSettings | undefined) {
  const accounts = useStartAccounts(!linked);
  const groups = useStartGroups(!linked);
  const worktrees = useMemo(() => linked?.lanes ?? scheduleLanes(board.lanes), [linked?.lanes, board.lanes]);
  const folder = draft.folder;
  const sections = useMemo((): PickerSection[] => {
    const gone = folder && !worktrees.some((l) => l.path === folder) ? [{ key: 'gone', options: [{ id: folder, text: folder, label: tildePath(folder), detail: 'Not on the board', lead: <Icon name="folder" size={12} /> }] }] : [];
    return [{ key: 'none', options: [chatOption('')] }, ...gone, ...laneSections(laneGroups(worktrees, board.pinnedWorktrees ?? []), (l) => l.path)];
  }, [worktrees, board.pinnedWorktrees, folder]);
  const worktree = worktrees.find((l) => l.path === folder);
  const autoGroup = useAutoGroupIn(worktree?.project ?? null, !linked);
  const helpers = devices?.enabled || draft.helperDevice ? helperPlaces(devices, draft.helperDevice) : null;
  const from = linked ?? { accounts, groups, lanes: board.lanes, usage: board.usage, helpers };
  return { accounts: from.accounts, groups: from.groups, lanes: from.lanes, usage: from.usage, helpers: from.helpers, autoGroup: linked ? undefined : autoGroup, sections, worktree };
}

/** A move of the bot to another machine that's under way, read as its settings open. */
function usePendingMove(id: string | undefined, onError: (words: string) => void): PendingMove | null {
  const [pending, setPending] = useState<PendingMove | null>(null);
  const failed = useLatest(onError);
  useEffect(() => {
    if (!id) return;
    let live = true;
    botMoveStatus(id).then(
      (result) => { if (live) setPending(result); },
      (e: unknown) => { if (live) failed.current(String(e)); },
    );
    return () => { live = false; };
  }, [id, failed]);
  return pending;
}

/** A new bot's draft, made of a session of yours (bots.ts `botOfSession`). */
function newBotOf({ session, lane }: BotOfSession['of'], lanes: readonly Lane[]): Bot {
  return { ...newBot(''), ...botOfSession(session, lane, lanes) };
}

/** Where the page's way back goes, by name, and showing its bot's conversation. */
export interface BotPagePlace {
  back: string;
  onConversation?: () => void;
}

/** The page's strip: its way back, and Open conversation for a bot there is. */
export function botPageOf({ back, onConversation }: BotPagePlace) {
  return { back, end: onConversation && <Button variant="ghost" size="sm" onClick={onConversation}>Open conversation</Button> };
}

type BotTab = 'settings' | 'work' | 'team';

export interface BotDialogProps {
  page: BotPagePlace;
  /** The bot to change, or none for a new one. */
  bot: BotItem | null;
  /** The session of yours a new one is made of, which goes on as its first. */
  from?: BotOfSession['of'];
  /** It was made of that session. */
  onMade?: () => void;
  devices?: DevicesView | null;
  board: Board;
  now: number;
  /** Where a new one's sessions start: the worktree the window has selected, if any. */
  folder?: string;
  onMoved?: (message: string) => void;
  /** Shows one of the schedules that wake it in Schedules (Its work), the page going. */
  onShowSchedule?: (id: string) => void;
  /** A bot on another of your machines: what it starts on and in there, and its work, all from
   *  there, and Save sends it there. Its picture and a move stay there. */
  linked?: LinkedSettings;
}

export function BotDialog({ page, bot, from, onMade, board, devices, now, folder = '', onMoved, onShowSchedule, linked }: BotDialogProps) {
  // As a new one starts out: what you write over it is yours to lose.
  const [blank] = useState(() => (from ? newBotOf(from, board.lanes) : newBot(folder)));
  const [draft, setDraft] = useState<Bot>(() => (bot ? botOfItem(bot) : blank));
  const [slugTouched, setSlugTouched] = useState(!!bot);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const choices = useBotChoices(board, devices, draft, linked);
  const { worktree } = choices;
  const nameRef = useRef<HTMLInputElement>(null);
  // A new one is named first; one there is takes the keyboard as a page does.
  const isNew = !bot;
  useEffect(() => { if (isNew) nameRef.current?.focus(); }, [isNew]);
  const slug = slugTouched ? draft.slug : slugOf(draft.name);
  const [tab, setTab] = useState<BotTab>('settings');
  const face = useBotFace(draft, setDraft, bot, choices.accounts, !!linked);
  const watch = useBotWatch(bot, board, draft, setDraft, face.choose);
  // Delete bot… asks over them, these settings kept as they are to go back to.
  const [deleting, setDeleting] = useState(false);
  const [moving, setMoving] = useState('');
  const pending = usePendingMove(bot?.id, setError);

  // Saved here, a picture drawn here and picked is its face, while its face is a picture, and what
  // it keeps watch over follows the bot as it's saved, a new one by the id it was given.
  const saveHere = (b: Bot) => botOp(from ? { op: 'adopt', bot: b, session: from.session.key } : { op: 'save', bot: b }, b.drawn != null ? face.chosen : null).then((done) => watch.apply(done && 'slug' in done ? done.id : b.id));
  const save = () => {
    setBusy(true);
    setError(null);
    const saved = { ...draft, name: draft.name.trim(), slug };
    (linked?.save ?? saveHere)(saved).then(
      () => {
        setBusy(false);
        closeBotDialog();
        onMade?.();
      },
      (e: unknown) => {
        setBusy(false);
        setError(String(e));
        // Asked as you were leaving, it stays, saying why.
        stayOnBotPage();
      },
    );
  };
  // A schedule that wakes it shows in Schedules, the page going, once nothing Save would change
  // waits here: closing would lose it.
  const unsaved = (b: BotItem) => botUnsaved(b, draft, { autoEmoji: face.auto, watch: watch.changed, picture: face.chosen != null });
  // A new one holds something once you name it or tell it anything.
  const holds = useLatest(() => busy || (bot ? unsaved(bot) : draft.name !== blank.name || draft.prompt !== blank.prompt));
  useEffect(() => holdBotPage(() => holds.current()), [holds]);
  const leaving = useLeavingBotPage();
  const savable = !!draft.name.trim() && !!draft.prompt.trim();
  const showSchedule = (id: string) => {
    if (bot && unsaved(bot)) return setError('Save or cancel what you changed first, then open a schedule.');
    closeBotDialog();
    onShowSchedule?.(id);
  };
  // Its schedules paused or not, under Woken by: saved with the rest.
  const pause = (b: BotItem): BotPause => ({ paused: draft.paused, saved: draft.paused === b.paused, onPause: (paused) => setDraft((d) => ({ ...d, paused })) });

  // What's asked over the page, which stays as it was left under it.
  const over = () => {
    if (linked?.over) return linked.over;
    if (pending && bot) return <PendingMoveDialog bot={bot} pending={pending} onMoved={onMoved} />;
    if (moving && bot && devices) return <MoveBot bot={bot} devices={devices} device={moving} back={() => setMoving('')} done={(message) => { onMoved?.(message); closeBotDialog(); }} />;
    if (deleting && bot) return <BotDeleteDialog bot={bot} board={board} machine={linked?.machine} onBack={() => setDeleting(false)} onDone={closeBotDialog} />;
    if (leaving) return <LeaveBotPage name={bot ? bot.name : draft.name.trim() || 'the new bot'} isNew={!bot} busy={busy} savable={savable} onSave={save} />;
    return null;
  };
  return (
    <>
    <Dialog
      page={botPageOf(page)}
      className="ca-scheddlg ca-botdlg"
      title={bot ? 'Bot settings' : 'New bot'}
      // What a bot is, said once and short, as one is made, with the way round all these settings:
      // a session with Codealong's skill makes one from what you ask (`codealong bot add`). Where
      // one on another machine lives.
      lede={bot ? linked?.lede : from ? `Your session “${from.session.title}” goes on as its first, with its conversation, where it is. The ones after it start where you say here, from its notes.` : NEW_BOT_LEDE}
      busy={busy}
      onClose={leaveBotPage}
      onSubmit={save}
      aside={
        error ? (
          <span className="ca-form-error">{error}</span>
        ) : bot ? (
          // Asks first, saying what goes with it (BotDelete.tsx).
          <Button variant="ghost" size="sm" onClick={() => setDeleting(true)}>
            Delete bot…
          </Button>
        ) : undefined
      }
      foot={
        <>
          <Button variant="ghost" size="sm" onClick={closeBotDialog}>
            Cancel
          </Button>
          <Button variant="primary" size="sm" type="submit" disabled={busy || !savable}>
            {bot ? 'Save' : 'Make bot'}
          </Button>
        </>
      }
    >
      <div className="ca-dialog-body ca-scheddlg-body">
        <div className="ca-botdlg-who">
          <FaceButton draft={draft} setDraft={setDraft} bot={bot} face={face} linked={!!linked} />
          <div className="ca-botdlg-names">
            <input ref={nameRef} className="ca-botdlg-name" aria-label="Its name" title="Its name" value={draft.name} spellCheck={false} placeholder="Name it" onChange={(e) => setDraft({ ...draft, name: e.target.value })} />
            <label className="ca-botdlg-handle" title="What it's named by in a command or a message">
              <code>{BOT_PREFIX}</code>
              <input
                aria-label="What it's named by in a command or a message"
                readOnly={!!linked}
                value={slug}
                spellCheck={false}
                placeholder="security"
                onChange={(e) => {
                  setSlugTouched(true);
                  setDraft({ ...draft, slug: e.target.value.toLowerCase() });
                }}
              />
            </label>
          </div>
        </div>
        {bot && <DialogTop bot={bot} tab={tab} onTab={setTab} />}
        {tab === 'team' && bot ? (
          <BotTeam draft={draft} setDraft={setDraft} project={worktree?.project} />
        ) : tab === 'work' && bot ? (
          <div className="ca-botface ca-botdlg-work">
            {linked?.work(pause(bot)) ?? <BotWork bot={bot} schedules={board.schedules} now={now} onShowSchedule={onShowSchedule && showSchedule} pause={pause(bot)} />}
          </div>
        ) : (
          <BotSettings bot={bot} draft={draft} setDraft={setDraft} choices={choices} watch={watch} linked={linked} devices={devices} now={now} onMove={setMoving} />
        )}
      </div>
    </Dialog>
    {over()}
    </>
  );
}

interface BotSettingsProps {
  bot: BotItem | null;
  draft: Bot;
  setDraft: Dispatch<SetStateAction<Bot>>;
  choices: ReturnType<typeof useBotChoices>;
  watch: ReturnType<typeof useBotWatch>;
  linked?: LinkedSettings;
  devices?: DevicesView | null;
  now: number;
  /** Asks about moving it to the machine picked. */
  onMove: (device: string) => void;
}

/** Its Settings tab, all a new one has: where it starts, on what and with which standing prompt, how
 *  long a session goes on, what it keeps watch over and what it may do. */
function BotSettings({ bot, draft, setDraft, choices, watch, linked, devices, now, onMove }: BotSettingsProps) {
  const { worktree } = choices;
  return (
    <>
      <div className="ca-scheddlg-row">
        <FieldPicker
          name="Where its sessions start"
          prefix="In"
          sections={choices.sections}
          value={draft.folder}
          said={worktree ? { label: `${worktree.project} · ${worktree.origin === 'main' ? `${worktree.callsign} (main checkout)` : worktree.callsign}`, detail: laneBranch(worktree) } : undefined}
          none="A chat of its own"
          placeholder="Worktree, branch, repo or project"
          onPick={(folder) => setDraft({ ...draft, folder })}
        />
        <Select label="Where its sessions run" value={(draft.place ?? '') as StartPlace | ''} options={PLACES} onPick={(p) => setDraft({ ...draft, place: p || null })} />
      </div>
      <AgentPromptBox
        accounts={choices.accounts}
        groups={choices.groups}
        autoGroup={choices.autoGroup}
        lanes={choices.lanes}
        usage={choices.usage}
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
      <div className="ca-botdlg-options">
        {!linked && <Select label="What it keeps watch over" title={WATCH} value={watch.value} options={watch.choices} onPick={watch.pick} />}
        <Select
          label="How long a session of it goes on"
          title="How long a session of it goes on: one for good, its harness compacting its conversation as it fills, unless you set a time for a new one to take over from its notes, told of the one before (never while that one waits on you)"
          value={draft.freshAfter}
          options={FRESH.some((f) => f.id === draft.freshAfter) ? FRESH : [...FRESH, { id: draft.freshAfter, label: `New session after ${draft.freshAfter}` }]}
          onPick={(freshAfter) => setDraft({ ...draft, freshAfter })}
        />
        {bot && !linked && devices?.enabled && devices.devices.length > 0 && (
          <Select
            label="Home machine"
            title="Move the saved bot, its conversation, notes and schedules to a linked machine"
            value=""
            options={[{ id: '', label: `Home · ${deviceLabel(devices.me.name)}` }, ...devices.devices.map((d) => ({ id: d.short, label: `Move to ${deviceLabel(d.name)}…` }))]}
            onPick={onMove}
          />
        )}
        {choices.helpers && (
          <Select
            label="Where helpers run"
            title="For chats and fresh worktrees. Automatic placement checks load, the repo and available accounts. Work in an existing checkout stays here."
            value={draft.helperDevice ?? ''}
            options={choices.helpers}
            onPick={(helperDevice) => setDraft({ ...draft, helperDevice })}
          />
        )}
        <BotMay draft={draft} setDraft={setDraft} />
        {!bot && <TeamCanAsk draft={draft} setDraft={setDraft} project={worktree?.project} />}
      </div>
    </>
  );
}

/** Asked as you leave its settings with something Save would change. */
function LeaveBotPage({ name, isNew, busy, savable, onSave }: { name: string; isNew: boolean; busy: boolean; savable: boolean; onSave: () => void }) {
  return (
    <Dialog
      title={isNew ? 'Make this bot?' : 'Save your changes?'}
      lede={isNew ? `You haven’t made ${name} yet.` : `You changed the settings of ${name}.`}
      busy={busy}
      onClose={stayOnBotPage}
      aside={<Button variant="ghost" size="sm" disabled={busy} onClick={closeBotDialog}>Discard</Button>}
      foot={
        <>
          <Button variant="ghost" size="sm" disabled={busy} onClick={stayOnBotPage}>
            Keep editing
          </Button>
          <Button variant="primary" size="sm" disabled={busy || !savable} onClick={onSave}>
            {isNew ? 'Make bot' : 'Save'}
          </Button>
        </>
      }
    />
  );
}

/** How a bot goes about things and what it may do past what every agent may, each a checkbox:
 *  quiet, starting and messaging sessions, and waking them. */
function BotMay({ draft, setDraft }: { draft: Bot; setDraft: (b: Bot) => void }) {
  return (
    <div className="ca-scheddlg-checks">
      <label className="ca-check" title="Its sessions don't wait on you when they end their turn: only when they ask you something">
        <CheckBox checked={draft.quiet} onChange={(quiet) => setDraft({ ...draft, quiet })} />
        <span>Quiet</span>
      </label>
      <label className="ca-check" title={`It may start sessions (codealong start, a helper), each spending usage. ${NEVER}`}>
        <CheckBox checked={draft.may.start} onChange={(start) => setDraft({ ...draft, may: { ...draft.may, start } })} />
        <span>May start sessions</span>
      </label>
      <label className="ca-check" title={`It may message other sessions (codealong session send). ${NEVER}`}>
        <CheckBox checked={draft.may.send} onChange={(send) => setDraft({ ...draft, may: { ...draft.may, send } })} />
        <span>May message sessions</span>
      </label>
      <label className="ca-check" title={`Its messages go as yours would: a session that has stopped is resumed for one, and one that skips permission prompts takes one without asking you first. Only you can turn this on. ${NEVER}`}>
        <CheckBox checked={draft.may.send && draft.may.wake} disabled={!draft.may.send} onChange={(wake) => setDraft({ ...draft, may: { ...draft.may, wake } })} />
        <span>May wake sessions</span>
      </label>
    </div>
  );
}

interface TeamCanAskProps {
  draft: Bot;
  setDraft: (b: Bot) => void;
  /** The project of the worktree it starts in; none for a chat of its own. */
  project?: string;
}

/** Whether a bot's project's team can ask it. */
function TeamCanAsk({ draft, setDraft, project }: TeamCanAskProps) {
  return (
    <label
      className="ca-check"
      title={
        project
          ? `Anyone on ${project}’s team can @mention it in a channel, or in a direct message with you: it’s sent the thread and answers there. It runs here, on your accounts.`
          : 'It answers its project’s team: pick a worktree in a project first.'
      }
    >
      <CheckBox checked={!!draft.team && !!project} disabled={!project} onChange={(team) => setDraft({ ...draft, team })} />
      <span>Team can ask it</span>
    </label>
  );
}

/** Its Team tab: what its project's team can do with it. */
function BotTeam({ draft, setDraft, project }: TeamCanAskProps) {
  return (
    <section className="ca-botdlg-team">
      <TeamCanAsk draft={draft} setDraft={setDraft} project={project} />
      <p className="ca-schedinsp-note">
        {project
          ? `Anyone on ${project}’s team can @mention it in a channel, or in a direct message with you, and it answers there. It runs where the bot lives, on your accounts.`
          : 'It answers its project’s team. Pick a worktree in a project in Settings first.'}
      </p>
    </section>
  );
}

/** The page's tabs, for a bot there is. */
function DialogTop({ bot, tab, onTab }: { bot: BotItem; tab: BotTab; onTab: (t: BotTab) => void }) {
  return (
    <div className="ca-botdlg-top">
      <Tabs
        label="Bot settings"
        idBase="ca-botdlg"
        value={tab}
        onPick={onTab}
        tabs={[
          { id: 'settings', label: 'Settings', title: 'Who it is, where it works and what it may do' },
          { id: 'work', label: 'Its work', count: bot.triggers.length || null, title: 'What wakes it, its notes, its sessions and what came of what was sent to it' },
          { id: 'team', label: 'Team', title: 'Whether its project’s team can ask it' },
        ]}
      />
    </div>
  );
}

/** Keep a saved destination visible even after unlinking, so editing a bot can't silently
 *  send its next helper somewhere else. */
export function helperPlaces(devices?: DevicesView | null, current?: string) {
  const options = [
    { id: '', label: 'Helpers on this machine' },
    { id: 'auto', label: 'Helpers on any available machine' },
  ];
  for (const d of devices?.devices ?? []) {
    const state = !d.online ? ' (away)' : !d.remoteControl ? ' (remote control off)' : !d.delegation ? ' (update needed)' : '';
    options.push({ id: d.key, label: `Helpers on ${deviceLabel(d.name)}${state}` });
  }
  if (current && !options.some((o) => o.id === current)) options.push({ id: current, label: `Helpers on ${current.slice(0, 10)} (unavailable)` });
  return options;
}

function PendingMoveDialog({ bot, pending, onMoved }: {
  bot: BotItem; pending: PendingMove; onMoved?: (message: string) => void;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const name = deviceLabel(pending.device);
  const cancel = () => {
    if (busy || pending.cancelling) return;
    setBusy(true);
    cancelBotMove(bot.id, pending.ticket).then(
      (message) => { onMoved?.(message); closeBotDialog(); },
      (e: unknown) => { setBusy(false); setError(String(e)); },
    );
  };
  return (
    <Dialog
      title={pending.cancelling ? 'Cancellation requested' : `Moving ${bot.name} to ${name}`}
      className="ca-scheddlg ca-botmove"
      lede={pending.cancelling
        ? `Waiting for ${name} to confirm whether it already took over ${bot.name}.`
        : `The current turn finishes here. If the transfer has started, ${name} must confirm it hasn’t already taken over before this bot can resume here.`}
      onClose={closeBotDialog}
      busy={busy}
      foot={<>
        {!pending.cancelling && <Button variant="ghost" size="sm" onClick={cancel} disabled={busy}>Cancel move</Button>}
        <Button variant="primary" size="sm" onClick={closeBotDialog} disabled={busy}>Close</Button>
      </>}
    >
      {error && <div role="alert" className="ca-form-error">{error}</div>}
    </Dialog>
  );
}

/** A move has its own confirmation. Picking a machine never changes the saved bot. */
export function MoveBot({ bot, devices, device, back, done }: {
  bot: BotItem; devices: DevicesView; device: string; back: () => void; done: (message: string) => void;
}) {
  const [account, setAccount] = useState<string | null>(null);
  const [folder, setFolder] = useState<string | null>(null);
  const [plan, setPlan] = useState<BotHomePlan | null>(null);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const target = devices.devices.find((d) => d.short === device);
  const name = target ? deviceLabel(target.name) : 'another machine';
  const choice = useMemo(() => ({ bot: bot.id, device, account, folder, commit: false, reviewed: null }), [bot.id, device, account, folder]);
  const [checked, setChecked] = useState<typeof choice | null>(null);
  useEffect(() => {
    let live = true;
    setError('');
    botHome(choice).then(
      (next) => { if (live) { setPlan(next); setChecked(choice); } },
      (e: unknown) => { if (live) setError(String(e)); },
    );
    return () => { live = false; };
  }, [choice]);
  const ready = !!plan && checked === choice && !plan.problem && !!target?.online && !!target.remoteControl;
  const submit = () => {
    if (!ready || busy) return;
    setBusy(true);
    setError('');
    botHome({ ...choice, account: plan.account, folder: plan.folder, commit: true, reviewed: plan.review }).then(
      (result) => {
        if (result.pending) done(`${bot.name} will move to ${name} after its current turn. Codealong retries if the connection drops.`);
        else {
          setPlan(result);
          if (!result.problem) setError('The move details changed. Check them again before moving.');
          setBusy(false);
        }
      },
      (e: unknown) => { setBusy(false); setError(String(e)); },
    );
  };
  const problem = error || (checked === choice && plan?.problem);
  return (
    <Dialog
      title={`Move ${bot.name} to ${name}?`}
      className="ca-scheddlg ca-botmove"
      lede="Its current turn finishes here. A new session starts there from its saved settings and notes. Earlier sessions stay on their original machines."
      onClose={back}
      onSubmit={submit}
      busy={busy}
      foot={<>
        <Button variant="ghost" size="sm" onClick={back} disabled={busy}>Back</Button>
        <Button variant={ready ? 'primary' : 'ghost'} key={ready ? 'move' : 'checking'} type="submit" size="sm" disabled={!ready || busy}>{busy ? 'Requesting move…' : 'Move bot'}</Button>
      </>}
    >
      <div className="ca-dialog-body ca-scheddlg-body">
        {plan && <>
          <div className="ca-field">
            <span>Home machine</span>
            <div>{deviceLabel(devices.me.name)} → {name}</div>
            <small>Conversation, open questions, queued messages and {plan.count} {plan.count === 1 ? 'schedule' : 'schedules'} move together, with everything in its folder and theirs ({plan.carried}), notes and scripts among them. Only saved settings move.</small>
          </div>
          <div className="ca-field">
            <span>Account on {name}</span>
            <div className="ca-scheddlg-row">
              <Select label="Destination account" value={plan.account} options={[
                ...(!plan.accounts.includes(plan.account) ? [{ id: plan.account, label: `${plan.account} (unavailable)` }] : []),
                ...plan.accounts.map((a) => ({ id: a, label: a === 'auto' ? 'Auto' : a })),
              ]} onPick={setAccount} />
            </div>
            <small>{plan.picked && `Would start on ${plan.picked}. `}Changing accounts uses the new account’s default model and effort.</small>
          </div>
          {bot.folder && <div className="ca-field">
            <span>Checkout on {name}</span>
            <div className="ca-scheddlg-row">
              <Select label="Destination checkout" value={plan.folder} options={[
                { id: '', label: 'Choose a checkout…' },
                ...plan.folders.map(([id, branch]) => ({ id, label: `${tildePath(id)} · ${branch}` })),
              ]} onPick={setFolder} />
            </div>
          </div>}
          {plan.warnings.map((w) => <div className="ca-schedinsp-note" key={w}>{w}</div>)}
        </>}
        {problem ? <div role="alert" className="ca-form-error">{problem}</div> : checked !== choice && <div role="status">Checking {name}…</div>}
      </div>
    </Dialog>
  );
}
