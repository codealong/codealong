// Making a bot, or changing one (bots.ts), on a page in place of the list and the panel (botDialog.ts,
// MainDialogs.tsx `BotPageHost`): its name, its face (the emoji its sessions wear, or a
// robot an account that draws makes of it: BotFacePicker.tsx), what it's named by
// (`bot:<slug>`, made from its name for a new one), where its sessions start, on what and with
// which standing prompt (AgentPromptBox.tsx, as a schedule's dialog has it), how long a session of
// it goes on before a new one takes over from its notes, what it keeps watch over as an
// orchestrator does (useBotWatch.ts), and what it may do. An existing bot's page has Team beside
// that, whether its project's team can ask it, and Its work: what wakes it, with Pause its schedules (what you and other
// sessions write still reaches it), its sessions and what came of what was sent to it
// (BotFace.tsx `BotWork`), where its session's panel had a face of its own, each schedule a click
// from Schedules. Notes has all it keeps between its sessions (BotNotes.tsx). The engine checks what's saved (bots/mod.rs `check`) and says why it can't be.
// The schedules that wake it are made in Schedules (Wakes a bot). A bot on another of your
// machines gets this page too, with that machine's accounts, worktrees and schedules, saved
// there (LinkedBot.tsx). One your team shares starts with what everyone's copy is told, and has
// Team memory too (BotTeam.tsx); one of the team's you have no copy of opens here to add yours. A
// new one is asked for in fewer words, with all this under All settings (BotNew.tsx).
// Leaving it with something Save would change asks what becomes of it.

import { useEffect, useMemo, useRef, useState, type Dispatch, type ReactNode, type RefObject, type SetStateAction } from 'react';
import { botHome, botMoveStatus, botOp, cancelBotMove, teamBotOp } from '../api';
import { jobOf, mainCheckout } from '../botJobs';
import { BOT_PLACES as PLACES, BOT_PREFIX, botOfItem, botOfSession, botUnsaved } from '../bots';
import { closeBotDialog, holdBotPage, leaveBotPage, openingTab, openTeamBot, stayOnBotPage, useLeavingBotPage, type BotOfSession, type BotTab } from '../botDialog';
import { tildePath } from '../format';
import { useLatest } from '../latest';
import { laneBranch, laneGroups } from '../quick';
import { scheduleLanes } from '../schedules';
import { refreshTeamBots, sharedWords, teamBotOf, toAdd, useBotTeams, useTeamBots } from '../teamBots';
import { ALL_PROJECTS } from '../quick';
import { useAutoGroupIn, useAutoKeeps, useAutoPicks, useStartAccounts, useStartGroups } from '../startAccounts';
import { deviceLabel } from '../devices';
import type { Board, Bot, BotHomePlan, BotItem, BotOp, DevicesView, DrawnFace, Heard, Lane, PendingMove, StartPlace, TeamBot } from '../types';
import type { LinkedSettings } from './LinkedBot';
import { AgentPromptBox } from './AgentPromptBox';
import { BotDeleteDialog } from './BotDelete';
import { BotWork, type BotPause } from './BotFace';
import { AllSettings, BotAsks, BotCard, CardRow, UsesRow } from './BotCard';
import { BotNew, useNewBot, type NewBot } from './BotNew';
import { BotRuns, useBotRuns } from './BotRuns';
import { FaceButton, useBotFace } from './BotFacePicker';
import { BotNotes } from './BotNotes';
import { BotMemory, BotTeam, Part, People, SharedInstructions, StopSharing } from './BotTeam';
import { FieldPicker } from './FieldPicker';
import type { PickerSection } from './Picker';
import { chatOption, laneSections } from './pickerOptions';
import { Button, CheckBox, Dialog, Icon, Seg, Select, SessionEmblem, Tabs, type SegOption } from './primitives';
import { useBotWatch } from './useBotWatch';

// Each says what it is, with no label beside it.
const FRESH: { id: string; label: string }[] = [
  { id: '', label: 'One session, compacted as it fills' },
  { id: '12h', label: 'New session after half a day' },
  { id: '1d', label: 'New session after a day' },
  { id: '3d', label: 'New session after three days' },
  { id: '7d', label: 'New session after a week' },
];

/** What its sessions do without asking. */
const ACCESS = [
  { id: 'ask', label: 'Ask before it changes anything' },
  { id: '', label: 'Its account’s permissions' },
];

/** What a bot never does, whatever it may: said with what it may. */
const NEVER = 'Whatever it may do, a bot never reviews or approves a PR, removes a worktree or archives a session, and merges a PR only on your pick.';

/** What a new bot's box says while it's empty: a job, as you'd ask someone to do it. */
const NEW_HINT = 'Every weekday, look through our support inbox, tell me which messages need an answer from me, and draft replies to the rest.';

/** What an existing bot's box is for, while it's empty. */
const HINT = 'What it looks after and how. Each of its sessions starts from this, before what’s sent to it.';

/** What a bot is, over a new one's settings. */
const NEW_BOT_LEDE = 'An agent with a name of its own that keeps at a job for you, on a schedule or when you write to it. Or start a session and ask it to make the bot you want.';

/** What keeping watch is, said where it's picked. */
const WATCH = "What it keeps watch over for you, as an orchestrator: it's woken when something there needs a look (a session newly waiting on you, a session idle for 12 hours, a PR of yours waiting with no session told of it, two agents in one worktree), at most every 15 minutes, tags and suggests replies for what waits on you, and suggests archiving or revisiting idle sessions. One bot keeps watch over a project: one another bot keeps watch over now is taken from it.";


/** A new bot's draft, starting in `folder`. */
export function newBot(folder: string): Bot {
  return { id: '', slug: '', name: '', prompt: '', folder, account: '', freshAfter: '', paused: false, may: { send: true, start: true, wake: false }, createdAt: 0, updatedAt: 0 };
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
 *  it can start in (with the one `folder` names), what Auto starts from in that one and the boundary
 *  it keeps to there, and where its helpers can run (none to pick from while your machines aren't
 *  linked and it has no place for them). This machine's, or, for a bot on another (`linked`), that
 *  machine's. */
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
  const keeps = useAutoKeeps(autoGroup, board.signIns, !linked);
  const helpers = devices?.enabled || draft.helperDevice ? helperPlaces(devices, draft.helperDevice) : null;
  const autoPicks = useAutoPicks(worktree?.project ?? null, !linked);
  const from = linked ?? { accounts, groups, autoPicks, lanes: board.lanes, usage: board.usage, helpers };
  return { accounts: from.accounts, groups: from.groups, lanes: from.lanes, usage: from.usage, helpers: from.helpers, autoPicks: from.autoPicks, autoGroup: linked ? undefined : autoGroup, keeps, sections, worktree };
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

/** A copy of a team's bot to add: who it is comes from the team, and it asks before it changes
 *  anything until you say otherwise. It starts in the project's main checkout, where it has one. */
function newCopy(of: TeamBot, lanes: readonly Lane[]): Bot {
  return { ...newBot(mainCheckout(of.project, lanes)), name: of.name, emoji: of.emoji, prompt: of.prompt, slug: slugOf(of.name), asksFirst: true };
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

export interface BotDialogProps {
  page: BotPagePlace;
  /** The bot to change, or none for a new one. */
  bot: BotItem | null;
  /** The session of yours a new one is made of, which goes on as its first. */
  from?: BotOfSession['of'];
  /** The team's bot yours is to be a copy of. */
  adding?: TeamBot;
  /** It was made, of that session or not, or added: the bot's id, where it's known. */
  onMade?: (id: string) => void;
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

export function BotDialog({ page, bot, from, adding, onMade, board, devices, now, folder = '', onMoved, onShowSchedule, linked }: BotDialogProps) {
  // As a new one starts out: what you write over it is yours to lose.
  const [blank] = useState(() => (adding ? newCopy(adding, board.lanes) : from ? newBotOf(from, board.lanes) : newBot(folder)));
  const [draft, setDraft] = useState<Bot>(() => (bot ? botOfItem(bot) : blank));
  const [slugTouched, setSlugTouched] = useState(!!bot);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const choices = useBotChoices(board, devices, draft, linked);
  const { worktree } = choices;
  const other = drafterIn(board.bots, worktree?.project, draft.id);
  const nameRef = useRef<HTMLInputElement>(null);
  const isNew = !bot && !adding;
  const slug = slugTouched ? draft.slug : slugOf(draft.name);
  const [tab, setTab] = useState<BotTab>(openingTab);
  const team = teamBotOf(useTeamBots(), bot) ?? adding;
  const face = useBotFace(draft, setDraft, bot, choices.accounts, !!linked || !!adding);
  const watch = useBotWatch(bot, board, draft, setDraft, face.choose);
  const runs = useBotRuns(linked ? null : bot, board);
  const made = useNewBot({ board, accounts: choices.accounts, keeps: choices.keeps, draft, setDraft, blank: newBot, face, watch });
  // A new one is told its job first, or made of a session, named; one there is takes the keyboard as
  // a page does.
  const first = from ? nameRef : made.box;
  useEffect(() => { if (isNew) first.current?.focus(); }, [isNew, first]);
  // Delete bot… and Stop sharing… ask over them, these settings kept as they are to go back to.
  const [asking, setAsking] = useState<'delete' | 'stop' | null>(null);
  const [moving, setMoving] = useState('');
  const pending = usePendingMove(bot?.id, setError);

  const saver = saverOf({ bot, from, adding, linked, made, runs, drawn: face.chosen, watch });
  const save = () => {
    setBusy(true);
    setError(null);
    const saved = { ...draft, name: draft.name.trim(), slug };
    saver(saved).then(
      (id) => {
        setBusy(false);
        closeBotDialog();
        onMade?.(id);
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
  const unsaved = (b: BotItem) => botUnsaved(b, draft, { autoEmoji: face.auto, watch: watch.changed || runs.changed, picture: face.chosen != null });
  // A new one holds something once you name it or tell it anything.
  const holds = useLatest(() => busy || (bot ? unsaved(bot) : draft.name !== blank.name || draft.prompt !== blank.prompt || !!draft.own || !!draft.takes));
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

  const words = pageWords({ bot, from, adding, linked });
  // What's asked over the page, which stays as it was left under it.
  const over = () => {
    if (linked?.over) return linked.over;
    if (pending && bot) return <PendingMoveDialog bot={bot} pending={pending} onMoved={onMoved} />;
    if (moving && bot && devices) return <MoveBot bot={bot} devices={devices} device={moving} back={() => setMoving('')} done={(message) => { onMoved?.(message); closeBotDialog(); }} />;
    if (asking && bot) return <AskedFirst what={asking} bot={bot} board={board} machine={linked?.machine} onBack={() => setAsking(null)} />;
    if (leaving) return <LeaveBotPage bot={bot} draft={draft} make={words.make} busy={busy} savable={savable} onSave={save} />;
    return null;
  };
  const faceButton = <FaceButton draft={draft} setDraft={setDraft} bot={bot} face={face} linked={!!linked} fixed={adding && 'Its face, as the team shares it'} />;
  const nameField = <input ref={nameRef} className="ca-botdlg-name" aria-label="Its name" title="Its name" value={draft.name} readOnly={!!adding || (!!linked && !!draft.shared)} spellCheck={false} placeholder="Name it" onChange={(e) => setDraft({ ...draft, name: e.target.value })} />;
  const handle = (
    <Handle
      slug={slug}
      fixed={!!linked}
      onSlug={(next) => {
        setSlugTouched(true);
        setDraft({ ...draft, slug: next });
      }}
    />
  );
  const shared = !!adding || !!bot?.shared;
  const settings = <BotSettings bot={bot} shared={shared} other={other} draft={draft} setDraft={setDraft} choices={choices} watch={watch} linked={linked} devices={devices} onMove={setMoving} />;
  return (
    <>
    <Dialog
      page={botPageOf(page)}
      className="ca-scheddlg ca-botdlg"
      title={words.title}
      lede={words.lede}
      busy={busy}
      onClose={leaveBotPage}
      onSubmit={save}
      aside={
        error ? (
          <span className="ca-form-error">{error}</span>
        ) : bot ? (
          // Asks first, saying what goes with it (BotDelete.tsx).
          <Button variant="ghost" size="sm" onClick={() => setAsking('delete')}>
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
            {words.make}
          </Button>
        </>
      }
    >
      <div className="ca-dialog-body ca-scheddlg-body">
        {isNew ? (
          <>
            {!from && <TeamOffers />}
            <BotNew
              made={made}
              board={board}
              accounts={choices.accounts}
              keeps={choices.keeps}
              draft={draft}
              ofSession={!!from}
              box={<BotPrompt box={made.box} label="What it should take care of" hint={NEW_HINT} text={draft.prompt} onText={made.write} draft={draft} setDraft={setDraft} choices={choices} now={now} />}
              who={<div className="ca-botdlg-who">{faceButton}{nameField}</div>}
              where={<BotFolder draft={draft} setDraft={setDraft} choices={choices} />}
              settings={
                <>
                  <div className="ca-scheddlg-row">
                    {handle}
                    <BotPlace draft={draft} setDraft={setDraft} />
                  </div>
                  {settings}
                </>
              }
            />
          </>
        ) : (
          <>
            <div className="ca-botdlg-who">
              {faceButton}
              <div className="ca-botdlg-names">
                {nameField}
                {adding && <span className="ca-botdlg-by">{sharedWords(adding)}</span>}
              </div>
            </div>
            <DialogTop bot={bot} team={team} tab={tab} onTab={setTab} />
            <BotPart
              tab={tab}
              bot={bot}
              team={team}
              adding={!!adding}
              linked={!!linked}
              unsaved={!!bot && unsaved(bot)}
              now={now}
              project={worktree?.project}
              other={other}
              draft={draft}
              setDraft={setDraft}
              onStop={() => setAsking('stop')}
              work={() => bot && (linked?.work(pause(bot)) ?? <BotWork bot={bot} schedules={board.schedules} now={now} onShowSchedule={onShowSchedule && showSchedule} pause={pause(bot)} />)}
              notes={() => bot && <BotNotes bot={(linked ? devices?.bots : board.bots)?.find((b) => b.id === bot.id) ?? bot} machine={linked?.machine} now={now} />}
              settings={<SettingsTab bot={bot} shared={shared} linked={linked} board={board} draft={draft} setDraft={setDraft} choices={choices} now={now} runs={runs} watching={!!watch.value} handle={!adding && handle} rest={settings} onItsWork={() => setTab('work')} onShowSchedule={onShowSchedule && showSchedule} />}
            />
          </>
        )}
      </div>
    </Dialog>
    {over()}
    </>
  );
}

type Saver = Pick<BotDialogProps, 'bot' | 'from' | 'adding' | 'linked'> & { made: NewBot; runs: ReturnType<typeof useBotRuns>; drawn: DrawnFace | null; watch: ReturnType<typeof useBotWatch> };

/** Saves what the page holds, and says the bot's id: on its own machine, as your copy of the team's,
 *  of a session of yours, or here. Saved here, a picture drawn here and picked is its face, while
 *  its face is a picture, and what it keeps watch over follows the bot as it's saved, a new one by
 *  the id it was given; when one there is runs is saved after it. */
function saverOf({ bot, from, adding, linked, made, runs, drawn, watch }: Saver): (b: Bot) => Promise<string> {
  if (linked) return (b) => linked.save(b).then(() => b.id);
  if (adding) return (b) => teamBotOp({ op: 'add', room: adding.room, id: adding.id, version: adding.version, bot: b }).then(() => refreshTeamBots()).then(() => b.id);
  const opOf = (b: Bot): BotOp => {
    if (from) return { op: 'adopt', bot: b, session: from.session.key };
    return bot ? { op: 'save', bot: b } : made.op(b);
  };
  return async (b) => {
    const done = await botOp(opOf(b), b.drawn != null ? drawn : null);
    const id = done && 'slug' in done ? done.id : b.id;
    await watch.apply(id);
    // Last, so that one that can't be saved is all that's left to try again.
    if (bot) await runs.apply(id, b.name);
    return id;
  };
}

/** The page's title, what its button does, and what's said under it: what a bot is, said once and short, as one is made,
 *  with the way round all these settings (a session with Codealong's skill makes one from what you
 *  ask, `codealong bot add`); where one on another machine lives. */
function pageWords({ bot, from, adding, linked }: Pick<BotDialogProps, 'bot' | 'from' | 'adding' | 'linked'>): { title: string; make: string; lede?: string } {
  if (bot) return { title: 'Bot settings', make: 'Save', lede: linked?.lede };
  if (adding) return { title: 'Add a team bot', make: 'Add your copy' };
  return { title: 'New bot', make: 'Make bot', lede: from ? `Your session “${from.session.title}” goes on as its first, with its conversation, where it is. The ones after it start where you say here, from its notes.` : NEW_BOT_LEDE };
}

/** What it's named by in a command or a message. */
function Handle({ slug, fixed, onSlug }: { slug: string; fixed: boolean; onSlug: (slug: string) => void }) {
  const what = "What it's named by in a command or a message";
  return (
    <label className="ca-botdlg-handle" title={what}>
      <code>{BOT_PREFIX}</code>
      <input aria-label={what} readOnly={fixed} value={slug} spellCheck={false} placeholder="security" onChange={(e) => onSlug(e.target.value.toLowerCase())} />
    </label>
  );
}

interface BotPartProps {
  tab: BotTab;
  bot: BotItem | null;
  /** The bot as its team shares it, for your copy of one or one being added. */
  team?: TeamBot;
  adding: boolean;
  linked: boolean;
  unsaved: boolean;
  now: number;
  project?: string;
  /** Another bot that drafts your replies there (`DraftsReplies`). */
  other?: string;
  draft: Bot;
  setDraft: (b: Bot) => void;
  onStop: () => void;
  work: () => ReactNode;
  notes: () => ReactNode;
  settings: ReactNode;
}

/** What the page's tab shows: a bot being added has only what its team shares of it, to read. */
function BotPart({ tab, bot, team, adding, linked, unsaved, now, project, other, draft, setDraft, onStop, work, notes, settings }: BotPartProps) {
  const to = useBotTeams().find((t) => t.project === project);
  if (tab === 'memory' && team) return <BotMemory team={team} now={now} readOnly={adding} />;
  if (tab === 'team' && adding && team) return <div className="ca-teambot"><Part title="Who has a copy"><People team={team} now={now} /></Part></div>;
  if (tab === 'team' && bot) return <BotTeam bot={bot} project={project} to={linked ? undefined : to} team={team} unsaved={unsaved} now={now} onStop={onStop} asks={<TeamAsks draft={draft} setDraft={setDraft} project={project} />} drafts={<AgentsAsk draft={draft} setDraft={setDraft} project={project} other={other} linked={linked} />} />;
  if (tab === 'work' && bot) return <div className="ca-botface ca-botdlg-work">{work()}</div>;
  if (tab === 'notes' && bot) return notes();
  if (!adding && !bot?.shared) return settings;
  return (
    <>
      <SharedInstructions bot={bot} draft={draft} setDraft={setDraft} team={team} locked={linked} />
      <Part title="Your copy only"><p>{adding ? 'It runs on this computer and your accounts, and only you start it.' : 'Where it works, what it runs on, and anything you want to add to the instructions.'}</p></Part>
      {settings}
      {adding && <p className="ca-schedinsp-note">Its schedules stay with whoever made them. Yours starts with none.</p>}
    </>
  );
}

interface BotSettingsProps {
  bot: BotItem | null;
  /** It's a copy of a bot the team shares: what's written here is what you add to the team's
   *  instructions (BotTeam.tsx `SharedInstructions`), for it alone. */
  shared: boolean;
  /** Another bot that drafts your replies where it would work (`DraftsReplies`). */
  other?: string;
  draft: Bot;
  setDraft: Dispatch<SetStateAction<Bot>>;
  choices: ReturnType<typeof useBotChoices>;
  watch: ReturnType<typeof useBotWatch>;
  linked?: LinkedSettings;
  devices?: DevicesView | null;
  /** Asks about moving it to the machine picked. */
  onMove: (device: string) => void;
}

type Choices = ReturnType<typeof useBotChoices>;
type SettingProps = { draft: Bot; setDraft: Dispatch<SetStateAction<Bot>>; choices: Choices };

/** The worktree its sessions start in, or a chat of its own. */
function BotFolder({ draft, setDraft, choices }: SettingProps) {
  const { worktree } = choices;
  return (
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
  );
}

function BotPlace({ draft, setDraft }: Omit<SettingProps, 'choices'>) {
  return <Select label="Where its sessions run" value={(draft.place ?? '') as StartPlace | ''} options={PLACES} onPick={(p) => setDraft({ ...draft, place: p || null })} />;
}

interface SettingsTabProps extends SettingProps, Pick<BotDialogProps, 'bot' | 'linked' | 'board' | 'now' | 'onShowSchedule'> {
  shared: boolean;
  runs: ReturnType<typeof useBotRuns>;
  /** It keeps watch over a project, or will once saved. */
  watching: boolean;
  handle: ReactNode;
  /** What's under All settings besides its handle and where its sessions run. */
  rest: ReactNode;
  /** Shows Its work, which has the schedules of a bot on another machine. */
  onItsWork: () => void;
}

/** The Settings tab of a bot there is, or of a copy being added: what it takes care of, the card New
 *  bot has too (BotCard.tsx), and the rest under All settings. */
function SettingsTab({ bot, shared, linked, board, now, runs, watching, handle, rest, onItsWork, onShowSchedule, ...p }: SettingsTabProps) {
  const { draft, setDraft, choices } = p;
  // A copy's instructions are the team's, and another machine's connectors aren't read here.
  const needs = shared || linked ? undefined : jobOf(draft.prompt)?.needs;
  return (
    <>
      <StandingPrompt {...p} shared={shared} now={now} />
      <BotCard>
        {bot && (
          <CardRow label="Runs">
            {linked ? (
              <button type="button" className="ca-linkbtn ca-botform-more" onClick={onItsWork}>See its schedules on {linked.machine}</button>
            ) : (
              <BotRuns runs={runs} watching={watching} now={now} paused={draft.paused} onResume={() => setDraft({ ...draft, paused: false })} onShowSchedule={onShowSchedule} />
            )}
          </CardRow>
        )}
        <CardRow label="Where"><BotFolder {...p} /></CardRow>
        <UsesRow needs={needs} board={board} accounts={choices.accounts} account={draft.account} keeps={choices.keeps} />
        {/* A copy of the team's says it, as one that was told to ask does; its home's to change. */}
        {(shared || draft.asksFirst) && !linked && <CardRow label="May"><BotAccess draft={draft} setDraft={setDraft} /></CardRow>}
      </BotCard>
      <AllSettings>
        <div className="ca-scheddlg-row">
          {handle}
          <BotPlace draft={draft} setDraft={setDraft} />
        </div>
        {rest}
      </AllSettings>
    </>
  );
}

/** Whether its sessions ask before they change anything. */
function BotAccess({ draft, setDraft }: Omit<SettingProps, 'choices'>) {
  return (
    <Select
      label="Permissions"
      title="Ask before it changes anything has every session of it ask first, whatever its account's settings start one in"
      value={draft.asksFirst ? 'ask' : ''}
      options={ACCESS}
      onPick={(access) => setDraft({ ...draft, asksFirst: access === 'ask' })}
    />
  );
}

interface BotPromptProps extends SettingProps {
  label: string;
  hint: string;
  text: string;
  onText: (text: string) => void;
  now: number;
  /** A new bot's box, which the page goes by as it's written, and gives the keyboard. */
  box?: RefObject<HTMLTextAreaElement | null>;
}

/** What it's told, and what its sessions run on. */
function BotPrompt({ draft, setDraft, choices, label, hint, text, onText, now, box }: BotPromptProps) {
  return (
    <AgentPromptBox
      accounts={choices.accounts}
      groups={choices.groups}
      autoPicks={choices.autoPicks}
      usage={choices.usage}
      now={now}
      account={draft.account}
      model={draft.model ?? ''}
      effort={draft.effort ?? ''}
      prompt={text}
      defaultPrompt=""
      label={label}
      hint={hint}
      autoTitle="An account with room, picked again whenever a session of it starts."
      live={!!box}
      boxRef={box}
      onAgent={(account, model, effort) => setDraft({ ...draft, account, model: model || null, effort: effort || null })}
      onPrompt={onText}
    />
  );
}

/** Its standing prompt, or in a copy of a bot the team shares, what you add to the team's. */
function StandingPrompt({ shared, ...p }: SettingProps & { shared: boolean; now: number }) {
  const { draft, setDraft } = p;
  if (shared) return <BotPrompt {...p} label="What you add to its instructions" hint="Your own additions to its instructions (optional)" text={draft.own ?? ''} onText={(own) => setDraft({ ...draft, own })} />;
  return (
    <BotAsks title="What it takes care of">
      <BotPrompt {...p} label="What it takes care of" hint={HINT} text={draft.prompt} onText={(prompt) => setDraft({ ...draft, prompt })} />
    </BotAsks>
  );
}

/** The rest of its Settings tab, which a new one has under All settings: what to send it from the
 *  quick panel, what it keeps watch over, how long a session goes on and what it may do. */
function BotSettings({ bot, shared, other, draft, setDraft, choices, watch, linked, devices, onMove }: BotSettingsProps) {
  const { worktree } = choices;
  return (
    <>
      <input
        className="ca-botdlg-takes"
        aria-label="What work to send here from the quick panel"
        title="Short routing note for the quick panel (optional, e.g. small UI tweaks, bug fixes, follow-ups). Shared across linked machines like its name, and blanked when a boundary keeps this bot out."
        value={draft.takes ?? ''}
        placeholder="What to send here from the quick panel (optional, e.g. small features, UI tweaks, follow-ups)"
        onChange={(e) => setDraft({ ...draft, takes: e.target.value || undefined })}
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
        <Seg label="How much you hear from it" options={HEARD} value={draft.heard ?? 'normal'} onPick={(heard) => setDraft({ ...draft, heard: heard === 'normal' ? undefined : heard })} />
        <BotMay draft={draft} setDraft={setDraft} />
        {!bot && !shared && <TeamCanAsk draft={draft} setDraft={setDraft} project={worktree?.project} />}
        {!bot && <DraftsReplies draft={draft} setDraft={setDraft} project={worktree?.project} other={other} />}
      </div>
    </>
  );
}

/** Asked before it's deleted, or no longer shared. */
function AskedFirst({ what, bot, board, machine, onBack }: { what: 'delete' | 'stop'; bot: BotItem; board: Board; machine?: string; onBack: () => void }) {
  if (what === 'stop') return <StopSharing bot={bot} onBack={onBack} />;
  return <BotDeleteDialog bot={bot} board={board} machine={machine} onBack={onBack} onDone={closeBotDialog} />;
}

/** Asked as you leave its settings with something Save would change. */
function LeaveBotPage({ bot, draft, make, busy, savable, onSave }: { bot: BotItem | null; draft: Bot; make: string; busy: boolean; savable: boolean; onSave: () => void }) {
  const isNew = !bot;
  const name = bot?.name ?? (draft.name.trim() || 'the new bot');
  return (
    <Dialog
      title={isNew ? (make === 'Make bot' ? 'Make this bot?' : 'Add your copy?') : 'Save your changes?'}
      lede={isNew ? make === 'Make bot' ? `You haven’t made ${name} yet.` : `You haven’t added ${name} yet.` : `You changed the settings of ${name}.`}
      busy={busy}
      onClose={stayOnBotPage}
      aside={<Button variant="ghost" size="sm" disabled={busy} onClick={closeBotDialog}>Discard</Button>}
      foot={
        <>
          <Button variant="ghost" size="sm" disabled={busy} onClick={stayOnBotPage}>
            Keep editing
          </Button>
          <Button variant="primary" size="sm" disabled={busy || !savable} onClick={onSave}>
            {make}
          </Button>
        </>
      }
    />
  );
}

/** How much you hear of a bot's own turns: one scale, Loud being the opposite of Quiet. */
const HEARD: SegOption<Heard>[] = [
  { id: 'quiet', label: 'Quiet', title: 'It waits on you only when it needs you: what it says is in its conversation, for when you look' },
  { id: 'normal', label: 'Normal', title: 'What it says to you is Your turn' },
  { id: 'loud', label: 'Loud', title: 'What it says to you goes ahead of the rest of what waits on you, and your phone is told' },
];

/** What a bot may do past what every agent may, each a checkbox: starting and messaging sessions,
 *  and waking them. */
function BotMay({ draft, setDraft }: { draft: Bot; setDraft: (b: Bot) => void }) {
  return (
    <div className="ca-scheddlg-checks">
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

interface DraftsRepliesProps extends TeamCanAskProps {
  /** Another bot of the project's that does it. */
  other?: string;
  /** It runs on another machine, which has the setting. */
  linked?: boolean;
}

/** The bot, other than `not`, that drafts your replies in `project`: the first set to, as the engine
 *  picks it (drafts.rs `drafter`). */
export function drafterIn(bots: readonly BotItem[] | undefined, project: string | undefined, not: string): string | undefined {
  return project ? bots?.find((b) => b.draftsReplies && b.id !== not && b.project === project && !b.paused && b.archivedAt == null && !b.id.startsWith('@'))?.name : undefined;
}

/** Whether a bot has first look at what teammates' agents ask you about PRs, and drafts the reply
 *  (sharing/network/drafts.rs). One bot of a project does. */
function DraftsReplies({ draft, setDraft, project, other, linked }: DraftsRepliesProps) {
  const on = !!draft.draftsReplies && !!project;
  const cannot = linked ? 'Change it on the computer the bot runs on.' : !project ? 'It drafts them for its project: pick a worktree in a project first.' : other && !on ? `${other} drafts them for ${project}. Turn that off first.` : null;
  return (
    <label className="ca-check" title={cannot ?? `When an agent on ${project}’s team asks you a worded question about a PR, it gets the question first and drafts a reply. Cards with choices come straight to you. Only you post it.`}>
      <CheckBox checked={on} disabled={!!cannot} onChange={(draftsReplies) => setDraft({ ...draft, draftsReplies })} />
      <span>Draft my replies to teammates’ agents</span>
    </label>
  );
}

/** The same in its Team tab, with what it comes to. */
function AgentsAsk(props: DraftsRepliesProps) {
  return (
    <section className="ca-botdlg-team">
      <DraftsReplies {...props} />
      <p className="ca-schedinsp-note">
        When a teammate’s agent asks you a worded question about a PR, this bot gets the question first, for up to ten minutes. It reads the PR and leaves you a reply to post, change or ignore. Cards with choices come straight to you. Nothing is posted until you do. Each question is a turn on your accounts.
      </p>
      {props.other && !props.draft.draftsReplies && <p className="ca-schedinsp-note">{props.other} does this for {props.project} now.</p>}
    </section>
  );
}

/** The team's bots you have no copy of, over a new one's settings. */
function TeamOffers() {
  const offers = toAdd(useTeamBots(), ALL_PROJECTS);
  if (!offers.length) return null;
  return (
    <>
      <Part title="Shared by your team">
        <div role="list" aria-label="Shared by your team">
          {offers.map((b) => (
            <div key={b.id} role="listitem" className="ca-teambot-row">
              <span className="ca-teambot-offer" aria-hidden="true">{b.emoji ? <SessionEmblem emblem={{ emoji: b.emoji, name: b.name }} of={b.id} size={20} /> : <Icon name="robot" size={18} />}</span>
              <div>
                <strong>{b.name}</strong>
                <span>{sharedWords(b)}</span>
              </div>
              <Button size="sm" onClick={() => openTeamBot(b)}>Add your copy</Button>
            </div>
          ))}
        </div>
      </Part>
      <h4 className="ca-label ca-teambot-head">Or make a new one</h4>
    </>
  );
}

/** What its project's team can do with your copy, in its Team tab. */
function TeamAsks({ draft, setDraft, project }: TeamCanAskProps) {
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
function DialogTop({ bot, team, tab, onTab }: { bot: BotItem | null; team?: TeamBot; tab: BotTab; onTab: (t: BotTab) => void }) {
  return (
    <div className="ca-botdlg-top">
      <Tabs
        label="Bot settings"
        idBase="ca-botdlg"
        value={tab}
        onPick={onTab}
        tabs={[
          { id: 'settings', label: 'Settings', title: 'Who it is, where it works and what it may do' },
          ...(bot ? [{ id: 'work' as const, label: 'Its work', count: bot.triggers.length || null, title: 'What wakes it, its sessions and what came of what was sent to it' }] : []),
          ...(bot ? [{ id: 'notes' as const, label: 'Notes', title: 'What it keeps from one session to the next' }] : []),
          { id: 'team', label: 'Team', title: team ? 'Who has a copy' : 'Whether its project’s team can ask it, and sharing it with them' },
          ...(team ? [{ id: 'memory' as const, label: 'Team memory', count: team.memory.length || null, title: 'What every copy knows' }] : []),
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
