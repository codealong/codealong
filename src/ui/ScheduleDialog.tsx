// Making a schedule, or changing one (Schedules view): its name; when it runs, at times written in
// a few words (`weekdays 9:00`, previewed as you type: schedule_times), when a command it runs
// prints something new, when something happens on the board, or only when a script fires it;
// what it does, a new session each time, one session kept going, or a message to a session that's
// there, and the worktree it's in, each found by typing (FieldPicker.tsx); where and on what (the
// agent menu's Auto, routing groups and accounts, AgentPromptBox.tsx) with what it's told; which
// of your machines run it, once you've linked another (this one, one of them, preferring one, or
// each); and what it does when the last run is still going or a time is missed. The engine checks
// what's saved (schedules/mod.rs `check`) and says why it can't be.

import { useEffect, useMemo, useRef, useState } from 'react';
import { scheduleOp, scheduleTimes } from '../api';
import { tildePath } from '../format';
import { laneBranch, laneGroups } from '../quick';
import { asksRunsOn, fireCommand, preferOptions, scheduleLanes, scheduleSessions, sessionFolder } from '../schedules';
import { useAutoGroupIn, useStartAccounts, useStartGroups } from '../startAccounts';
import type { Board, BotItem, DevicesView, Schedule, ScheduleEvent, ScheduleRunsOn, ScheduleTimes, ScheduleWhen, StartPlace } from '../types';
import { AgentPromptBox } from './AgentPromptBox';
import { FieldPicker } from './FieldPicker';
import type { PickerSection } from './Picker';
import { chatOption, laneSections, sessionOption } from './pickerOptions';
import { BoxText, Button, CheckBox, Dialog, Icon, Seg } from './primitives';

type WhenKind = ScheduleWhen['kind'];

const WHENS: { id: WhenKind; label: string; title: string }[] = [
  { id: 'time', label: 'At times', title: 'At times you write: weekdays 9:00, every 2h, monthly 1 9:00' },
  { id: 'watch', label: 'A watch', title: 'When a command it runs every so often prints something it hasn’t before' },
  { id: 'event', label: 'On the board', title: 'When a PR merges, a PR’s checks fail, or a todo is ready' },
  { id: 'fired', label: 'When fired', title: 'Only when a script fires it (codealong schedule fire), or you press Run now' },
  { id: 'spare', label: 'Spare usage', title: 'When an account it starts on has much of its weekly limit left as that limit is about to reset' },
];

/** The kinds of when a schedule may be given here: a bot's runs on a watch only where it did already
 *  (its home machine edits the command), and never on spare usage, which starts sessions of its own. */
function whensFor(linked: boolean, had: WhenKind) {
  return linked ? WHENS.filter((w) => w.id !== 'spare' && (w.id !== 'watch' || had === 'watch')) : WHENS;
}

const PRESETS = ['weekdays 9:00', 'daily 18:00', 'every 2h', 'mon 9:00', 'monthly 1 9:00'];

const EVENTS: { id: ScheduleEvent; label: string }[] = [
  { id: 'pr-merged', label: 'A PR merges' },
  { id: 'checks-failed', label: 'A PR’s checks fail' },
  { id: 'todo-ready', label: 'A todo is ready' },
];

const TOS: { id: Schedule['run']['to']; label: string; title: string }[] = [
  { id: 'new', label: 'New session', title: 'A new session each time' },
  { id: 'thread', label: 'One session', title: 'The first run starts a session, and each later run is sent to it' },
  { id: 'session', label: 'A session', title: 'Each run is sent to a session that’s already there' },
  { id: 'bot', label: 'Wakes a bot', title: 'Each run goes to a bot’s session, as what this schedule wants of it now, or starts one' },
  { id: 'command', label: 'Run command', title: 'Runs a shell command through your login shell, with no agent session' },
];

const RUNS_ON: { id: ScheduleRunsOn['kind']; label: string; title: string }[] = [
  { id: 'this', label: 'This machine', title: 'Only this machine runs it' },
  { id: 'one', label: 'One of my machines', title: 'One of your machines each time: the one it prefers while it’s up and can run it, else the next that can' },
  { id: 'every', label: 'Every machine', title: 'Each of your machines runs it on its own' },
];

const RUNS_ON_HINT: Record<ScheduleRunsOn['kind'], string> = {
  this: 'Only this machine runs it, while it’s up and Codealong is open.',
  one: 'The machine it prefers runs it while it’s up and can, else the next that can, first choices before backups (Settings › Devices). Each keeps a copy, so one that’s asleep or off misses nothing.',
  every: 'Each of your machines runs it on its own; one without its worktree or account leaves it be.',
};

/** A schedule given a `when`: on spare usage, also a new session each time, one machine at a time. */
function withWhen(d: Schedule, when: ScheduleWhen): Schedule {
  if (when.kind !== 'spare') return { ...d, when };
  return { ...d, when, run: d.run.to === 'new' ? d.run : { ...d.run, to: 'new' }, runsOn: d.runsOn?.kind === 'every' ? { kind: 'one' } : d.runsOn };
}

/** What it may do, and where, for a `when` of this kind: one on spare usage starts a new session on
 *  the account with room, on one machine at a time, as each would spend the same room
 *  (schedules/mod.rs `spare_runs`). */
function tosFor(kind: WhenKind) {
  return kind === 'spare' ? TOS.filter((t) => t.id === 'new') : TOS;
}
function runsOnFor(kind: WhenKind) {
  return kind === 'spare' ? RUNS_ON.filter((o) => o.id !== 'every') : RUNS_ON;
}

const PLACES: { id: StartPlace | ''; label: string }[] = [
  { id: '', label: 'Out of sight' },
  { id: 'background', label: 'Background' },
  { id: 'terminal', label: 'Terminal' },
  { id: 'codealong', label: 'In Codealong' },
  { id: 'codex-app', label: 'Codex app' },
];

/** A `when` of another kind, keeping what the dialog had for each so switching back finds it. */
function whenOf(kind: WhenKind, kept: Partial<Record<WhenKind, ScheduleWhen>>): ScheduleWhen {
  if (kept[kind]) return kept[kind];
  switch (kind) {
    case 'time':
      return { kind, rule: 'weekdays 9:00' };
    case 'watch':
      return { kind, command: '', every: '5m', mode: 'lines' };
    case 'event':
      return { kind, event: 'pr-merged', repo: '', label: '', mine: false };
    case 'fired':
      return { kind };
    case 'spare':
      return { kind, left: 30, before: '8h' };
  }
}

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

/** Whether a schedule's runs start or keep sessions of its own (quiet, with notes): not one that
 *  runs a command, nor one that wakes a bot, whose sessions are the bot's. */
function startsOwn(to: Schedule['run']['to']): boolean {
  return to !== 'command' && to !== 'bot';
}

/** Whether a schedule can run on another of your machines: not an orchestrator, nor one that wakes
 *  a bot, which runs on this machine alone. */
function runsAnywhere(s: Schedule): boolean {
  return !s.orchestrates && s.run.to !== 'bot';
}

/** What a schedule that wakes a bot says (`To::Bot`): which bot, and what it wants of it now. */
function BotFields({ bots, run, onRun }: { bots: BotItem[]; run: Schedule['run']; onRun: (r: Partial<Schedule['run']>) => void }) {
  const options = [{ id: '', label: 'Pick a bot' }, ...bots.map((b) => ({ id: b.id, label: `${b.emoji ?? ''} ${b.name}`.trim() }))];
  return (
    <>
      <Select label="The bot it wakes" value={run.bot ?? ''} options={options} onPick={(bot) => onRun({ bot })} />
      <BoxText aria-label="What it asks of the bot" lines={6} hint="What this schedule wants of the bot now: the bot’s standing prompt says who it is" value={run.prompt} onChange={(e) => onRun({ prompt: e.target.value })} />
      <small>{bots.length === 0 ? 'There are no bots yet: Sessions › New bot makes one.' : 'The bot’s session gets it once it can, or a session starts for it, from the bot’s standing prompt and notes.'}</small>
    </>
  );
}

export interface ScheduleDialogProps {
  /** The schedule to change, or a new one's draft (no id). */
  schedule: Schedule;
  board: Board;
  /** Your machines, for which of them run it. */
  devices: DevicesView | null;
  now: number;
  onClose: () => void;
  /** It was saved: the saved schedule's id, to select it. */
  onSaved: (id: string) => void;
  linked?: { name: string; save: (schedule: Schedule) => Promise<void> };
}

export function ScheduleDialog({ schedule, board, devices, now, onClose, onSaved, linked }: ScheduleDialogProps) {
  const [draft, setDraft] = useState<Schedule>(schedule);
  const [kept, setKept] = useState<Partial<Record<WhenKind, ScheduleWhen>>>({ [schedule.when.kind]: schedule.when });
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const accounts = useStartAccounts();
  const groups = useStartGroups();
  const run = draft.run;
  const worktrees = useMemo(() => scheduleLanes(board.lanes), [board.lanes]);
  // Where it is: a worktree, by repo as the quick panel lists them, or none (a chat of its own,
  // or for a schedule that sends, your home folder); one saved that's no longer on the board stays.
  const worktreeSections = useMemo((): PickerSection[] => {
    const none =
      run.to === 'session' || run.to === 'command'
        ? { id: '', text: 'no worktree home folder', label: run.to === 'command' ? 'Home folder' : 'No worktree', detail: run.to === 'command' ? 'Runs in your home folder' : 'Its commands run in your home folder', lead: <Icon name="home" size={12} /> }
        : chatOption('');
    const gone = run.folder && !worktrees.some((l) => l.path === run.folder) ? [{ key: 'gone', options: [{ id: run.folder, text: run.folder, label: tildePath(run.folder), detail: 'Not on the board', lead: <Icon name="folder" size={12} /> }] }] : [];
    const groups = laneGroups(worktrees, board.pinnedWorktrees ?? []);
    return [{ key: 'none', options: [none] }, ...gone, ...laneSections(groups, (l) => l.path)];
  }, [worktrees, board.pinnedWorktrees, run.to, run.folder]);
  const worktree = worktrees.find((l) => l.path === run.folder);
  // A run on Auto starts from the group its worktree's project has for it (runner.rs `start_step`).
  const autoGroup = useAutoGroupIn(worktree?.project ?? null);
  // The session it sends to: those in its worktree first, then the rest, the latest first.
  const sessionSections = useMemo((): PickerSection[] => {
    const { here, rest } = scheduleSessions(board.lanes, run.folder, run.session);
    return [
      { key: 'here', head: worktree ? `In ${worktree.callsign}` : undefined, options: here.map((p) => sessionOption(p.lane, p.session, now)) },
      { key: 'rest', head: here.length > 0 ? 'Other sessions' : undefined, options: rest.map((p) => sessionOption(p.lane, p.session, now)) },
    ];
  }, [board.lanes, run.folder, run.session, worktree, now]);
  const name = useRef<HTMLInputElement>(null);
  useEffect(() => name.current?.focus(), []);

  const when = draft.when;
  const setWhen = (w: ScheduleWhen) => {
    setDraft((d) => withWhen(d, w));
    setKept((k) => ({ ...k, [w.kind]: w }));
  };
  const setRun = (r: Partial<Schedule['run']>) => setDraft((d) => ({ ...d, run: { ...d.run, ...r } }));
  const runsOn: ScheduleRunsOn = draft.runsOn ?? { kind: 'this' };
  // The machine it preferred, back when one of them runs it again.
  const keptPrefer = useRef(schedule.runsOn?.kind === 'one' ? (schedule.runsOn.prefer ?? '') : '');
  const setRunsOn = (kind: ScheduleRunsOn['kind'], prefer = keptPrefer.current) => {
    if (kind === 'one') keptPrefer.current = prefer;
    setDraft((d) => ({ ...d, runsOn: kind === 'one' ? { kind, prefer } : { kind } }));
  };

  const save = () => {
    setBusy(true);
    setError(null);
    const saved = { ...draft, name: draft.name.trim() };
    const request = linked ? linked.save(saved).then(() => saved.id) : scheduleOp({ op: 'save', schedule: saved }).then((s) => (s as Schedule).id);
    request.then(
      (id) => {
        setBusy(false);
        onSaved(id);
        onClose();
      },
      (e: unknown) => {
        setBusy(false);
        setError(String(e));
      },
    );
  };

  const worktreeField = (
    <FieldPicker
      name={run.to === 'session' ? 'The worktree it’s in: its project lists it, and its commands run there' : run.to === 'command' ? 'Where the command runs' : 'Where it starts'}
      prefix="In"
      sections={worktreeSections}
      value={run.folder}
      said={worktree ? { label: `${worktree.project} · ${worktree.origin === 'main' ? `${worktree.callsign} (main checkout)` : worktree.callsign}`, detail: laneBranch(worktree) } : undefined}
      none={run.to === 'command' ? 'Home folder' : 'Pick a worktree'}
      placeholder="Worktree, branch, repo or project"
      onPick={(folder) => setRun({ folder })}
    />
  );
  const labels = [{ id: '', label: 'Any todo' }, ...board.labels.map((l) => ({ id: l.name, label: `Labeled ${l.name}` }))];
  const repos = [...new Set(board.lanes.filter((l) => !l.device && l.repoSlug).map((l) => l.repoSlug as string))].sort();

  return (
    <Dialog
      className="ca-scheddlg"
      title={schedule.id ? 'Schedule settings' : 'New schedule'}
      lede={linked ? `Wakes ${linked.name}. Change shell commands on the home machine.` : 'A session Codealong starts, or a message it sends one, when its time comes or something happens. What it watches costs no usage: an agent runs only when it does.'}
      busy={busy}
      onClose={onClose}
      onSubmit={save}
      aside={error ? <span className="ca-form-error">{error}</span> : undefined}
      foot={
        <>
          <Button variant="ghost" size="sm" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="primary" size="sm" type="submit" disabled={busy || !draft.name.trim()}>
            {schedule.id ? 'Save' : 'Make schedule'}
          </Button>
        </>
      }
    >
      <div className="ca-dialog-body ca-scheddlg-body">
        <label className="ca-field">
          <span>Name</span>
          <input ref={name} value={draft.name} spellCheck={false} placeholder="Morning triage" onChange={(e) => setDraft({ ...draft, name: e.target.value })} />
        </label>

        {/* An orchestrator's when and what are its own (schedules/orchestrate.rs): only its agent,
            what it's told, where it runs and its options change here. */}
        {draft.orchestrates ? (
          <div className="ca-field">
            <span>When</span>
            <small>When something in {draft.orchestrates.project ?? 'every project without an orchestrator of its own'} needs a look: a session that starts to wait on you, a PR that moves, two agents in one worktree. {run.to === 'bot' ? 'It wakes its bot, which says what it may do and keeps one session going, with a new one taking over from its notes once that one is full.' : 'It keeps one session going.'}</small>
          </div>
        ) : (
          <div className="ca-field">
            <span>When</span>
            <Seg label="When" options={whensFor(!!linked, schedule.when.kind)} value={when.kind} onPick={(k) => setWhen(whenOf(k, kept))} />
          </div>
        )}
        {when.kind === 'time' && <TimeFields when={when} setWhen={setWhen} runsOn={runsOn} linked={!!linked} />}
        {when.kind === 'spare' && <SpareFields when={when} setWhen={setWhen} />}
        {when.kind === 'watch' && (
          <div className="ca-field">
            {linked ? <code className="ca-scheddlg-code">{when.command}</code> : <BoxText aria-label="The command it runs" lines={3} hint="gh api 'repos/acme/web/deployments?environment=production' --jq '.[0:5][] | {id, title: .sha}' -c" value={when.command} spellCheck={false} onChange={(e) => setWhen({ ...when, command: e.target.value })} />}
            <div className="ca-scheddlg-row">
              <label className="ca-scheddlg-inline">
                <span>Every</span>
                <input aria-label="How often it looks" value={when.every} spellCheck={false} onChange={(e) => setWhen({ ...when, every: e.target.value })} />
              </label>
              <Seg
                label="What its output is"
                options={[
                  { id: 'lines' as const, label: 'Each new line', title: 'Each line is one thing (a deploy, a message), run for once' },
                  { id: 'value' as const, label: 'Any change', title: 'Its whole output is one value, run for whenever it changes' },
                ]}
                value={when.mode}
                onPick={(mode) => setWhen({ ...when, mode })}
              />
            </div>
            <small>Runs through your login shell in its worktree. Its first look only notes what’s there. A line that’s JSON with an id is that thing, with its title, url and text.</small>
          </div>
        )}
        {when.kind === 'event' && !draft.orchestrates && (
          <div className="ca-field">
            <Seg label="What happens" options={EVENTS} value={when.event} onPick={(event) => setWhen({ ...when, event })} />
            {when.event === 'todo-ready' ? (
              <Select label="Which todos" value={when.label} options={labels} onPick={(label) => setWhen({ ...when, label })} />
            ) : (
              <div className="ca-scheddlg-row">
                <Select label="In which repo" value={when.repo} options={[{ id: '', label: 'In any repo' }, ...repos.map((r) => ({ id: r, label: r }))]} onPick={(repo) => setWhen({ ...when, repo })} />
                <label className="ca-check">
                  <CheckBox checked={when.mine} onChange={(mine) => setWhen({ ...when, mine })} />
                  <span>Only mine</span>
                </label>
              </div>
            )}
            <small>{when.event === 'todo-ready' ? 'A new session is linked to the todo and told it.' : 'Only what happens after it’s made; what’s there already isn’t run for.'}</small>
          </div>
        )}
        {when.kind === 'fired' && (
          <div className="ca-field">
            <code className="ca-scheddlg-code">{fireCommand(draft.name.trim() || 'name')}</code>
            <small>From the last step of a deploy script, a git hook, any program. With a key it runs once for each thing, however often it’s fired.</small>
          </div>
        )}

        {!draft.orchestrates && !linked && (
          <div className="ca-field">
            <span>Does</span>
            <Seg label="Does" options={tosFor(when.kind)} value={run.to} onPick={(to) => setRun({ to })} />
          </div>
        )}
        {linked && <label className="ca-field"><span>What it asks of the bot</span><BoxText aria-label="What it asks of the bot" lines={6} hint="Message for the bot" value={run.prompt} onChange={(e) => setRun({ prompt: e.target.value })} /></label>}
        {!linked && run.to === 'bot' && <BotFields bots={(board.bots ?? []).filter((b) => b.archivedAt == null || b.id === run.bot)} run={run} onRun={setRun} />}
        {run.to === 'command' ? (
          <div className="ca-field">
            {worktreeField}
            <textarea aria-label="Command to run when triggered" rows={3} placeholder="python3 scripts/cleanup.py" value={run.command ?? ''} spellCheck={false} onChange={(e) => setRun({ command: e.target.value })} />
            <small>Runs through your login shell with no agent session. Gets CODEALONG_SCHEDULE, CODEALONG_STATE_DIR, CODEALONG_SINCE and CODEALONG_FINDINGS (when triggered by a watch, event, check or fire).</small>
          </div>
        ) : run.to === 'session' ? (
          <>
            <FieldPicker
              name="The session it sends to"
              prefix="To"
              sections={sessionSections}
              value={run.session}
              none={run.session ? 'A session that’s gone' : 'Pick a session'}
              placeholder="Session, worktree, project or account"
              empty="No session matches."
              // A session brings its worktree, none for a chat: the project that lists the
              // schedule, and where its watch and Only if run.
              onPick={(session) => setRun({ session, folder: sessionFolder(board.lanes, session) })}
            />
            {worktreeField}
            <BoxText aria-label="What it sends" lines={6} hint="What it sends each time" value={run.prompt} onChange={(e) => setRun({ prompt: e.target.value })} />
          </>
        ) : (
          startsOwn(run.to) && <>
            <div className="ca-scheddlg-row">
              {!draft.orchestrates && worktreeField}
              <Select label="Where it runs" value={(run.place ?? '') as StartPlace | ''} options={PLACES} onPick={(p) => setRun({ place: p || null })} />
            </div>
            <AgentPromptBox
              accounts={accounts}
              groups={groups}
              autoGroup={autoGroup}
              lanes={board.lanes}
              usage={board.usage}
              now={now}
              account={run.account}
              model={run.model ?? ''}
              effort={run.effort ?? ''}
              prompt={run.prompt}
              defaultPrompt=""
              label="What it's told each run"
              hint="What it's told each run"
              autoTitle="The account the quick panel’s Auto would start, picked again at each run: an account with room (or from Auto’s routing group), the one whose week resets soonest."
              onAgent={(account, model, effort) => setRun({ account, model: model || null, effort: effort || null })}
              onPrompt={(prompt) => setRun({ prompt })}
            />
            <div className="ca-scheddlg-checks" hidden={!!draft.orchestrates}>
              <label className="ca-check">
                <CheckBox checked={run.worktree} onChange={(worktree) => setRun({ worktree })} />
                <span>A new worktree each time</span>
              </label>
              {run.to === 'new' && (
                <label className="ca-check">
                  <CheckBox checked={draft.overlap === 'allow'} onChange={(on) => setDraft({ ...draft, overlap: on ? 'allow' : 'skip' })} />
                  <span>Start another while the last one still works</span>
                </label>
              )}
            </div>
          </>
        )}

        {/* An orchestrator runs on this machine alone, for now (orchestrate.rs `check`). */}
        {asksRunsOn(devices, schedule.runsOn) && runsAnywhere(draft) && (
          <div className="ca-field">
            <span>Runs on</span>
            <Seg label="Runs on" options={runsOnFor(when.kind)} value={runsOn.kind} onPick={(kind) => setRunsOn(kind)} />
            {runsOn.kind === 'one' && <Select label="The machine it prefers" value={runsOn.prefer ?? ''} options={preferOptions(devices, runsOn.prefer ?? '')} onPick={(prefer) => setRunsOn('one', prefer)} />}
            <small>{RUNS_ON_HINT[runsOn.kind]}</small>
          </div>
        )}

        <div className="ca-field">
          <span>Options</span>
          <div className="ca-scheddlg-checks">
            {linked && <label className="ca-check"><CheckBox checked={draft.paused} onChange={(paused) => setDraft({ ...draft, paused })} /><span>Paused</span></label>}
            {startsOwn(run.to) && (
              <>
                <label className="ca-check" title="Its sessions don’t wait on you when they end their turn: only when they need you">
                  <CheckBox checked={draft.quiet} onChange={(quiet) => setDraft({ ...draft, quiet })} />
                  <span>Quiet</span>
                </label>
                <label className="ca-check" title="Each run is told of a notes file to read first and add to, so a new session still knows what the last ones found">
                  <CheckBox checked={draft.notes} onChange={(notes) => setDraft({ ...draft, notes })} />
                  <span>Keep notes between runs</span>
                </label>
              </>
            )}
            {draft.orchestrates && run.to !== 'bot' && (
              <>
                <label className="ca-check" title="It may message sessions (codealong session send). It never merges, reviews or approves a PR, or removes a worktree.">
                  <CheckBox checked={!!draft.orchestrates.send} onChange={(send) => setDraft({ ...draft, orchestrates: { ...draft.orchestrates, send } })} />
                  <span>May message sessions</span>
                </label>
                <label className="ca-check" title="It may start sessions (codealong start, a helper), each spending usage.">
                  <CheckBox checked={!!draft.orchestrates.start} onChange={(start) => setDraft({ ...draft, orchestrates: { ...draft.orchestrates, start } })} />
                  <span>May start sessions</span>
                </label>
              </>
            )}
            {!draft.orchestrates && (
              <label className="ca-check" title="After its first run that goes, it’s finished and nothing runs it again. Run now doesn’t count, so you can try it.">
                <CheckBox checked={!!draft.once} onChange={(once) => setDraft({ ...draft, once })} />
                <span>Run once, then stop</span>
              </label>
            )}
            {when.kind === 'time' && (
              <label className="ca-check" title="A time missed while the machine slept or Codealong was closed runs once, late, when it’s back">
                <CheckBox checked={draft.catchUp === 'once'} onChange={(on) => setDraft({ ...draft, catchUp: on ? 'once' : 'skip' })} />
                <span>Run a missed time when back</span>
              </label>
            )}
          </div>
          <label className="ca-scheddlg-inline">
            <span>Only if</span>
            <input readOnly={!!linked} aria-label="Only if this command succeeds and prints something" placeholder="A command; empty for always" value={draft.onlyIf} spellCheck={false} onChange={(e) => setDraft({ ...draft, onlyIf: e.target.value })} />
          </label>
          <label className="ca-scheddlg-inline">
            <span>At most</span>
            <input aria-label="Runs a day, at most" className="ca-scheddlg-num" inputMode="numeric" placeholder="any" value={draft.perDay ?? ''} onChange={(e) => setDraft({ ...draft, perDay: /^\d+$/.test(e.target.value) ? Number(e.target.value) : null })} />
            <span>runs a day</span>
          </label>
        </div>
      </div>
    </Dialog>
  );
}

/** How much of an account's limit is left, and how soon before it resets, for a schedule on spare
 *  usage. The percent is shown as typed, so it can be cleared to type another. */
function SpareFields({ when, setWhen }: { when: Extract<ScheduleWhen, { kind: 'spare' }>; setWhen: (w: ScheduleWhen) => void }) {
  const [left, setLeft] = useState(String(when.left));
  return (
    <div className="ca-field">
      <div className="ca-scheddlg-row">
        <label className="ca-scheddlg-inline">
          <span>At least</span>
          <input
            aria-label="How much of its limit is left, in percent"
            className="ca-scheddlg-num"
            inputMode="numeric"
            value={left}
            onChange={(e) => {
              setLeft(e.target.value);
              // What isn't a percent saves as none, which the engine says is too little.
              setWhen({ ...when, left: /^\d{1,3}$/.test(e.target.value) ? Math.min(Number(e.target.value), 255) : 0 });
            }}
          />
          <span>% left</span>
        </label>
        <label className="ca-scheddlg-inline">
          <span>Up to</span>
          <input aria-label="How long before its limit resets" className="ca-scheddlg-num" value={when.before} spellCheck={false} onChange={(e) => setWhen({ ...when, before: e.target.value })} />
          <span>before it resets</span>
        </label>
      </div>
      <small>Once for each account each time its limit comes round: a new session on an account with that much of its week left (its month, where that’s all it has). Never in the last hour before the reset.</small>
    </div>
  );
}

/** Show upcoming times only for a clock the window can actually preview. */
function TimeFields({ when, setWhen, runsOn, linked }: { when: Extract<ScheduleWhen, { kind: 'time' }>; setWhen: (w: ScheduleWhen) => void; runsOn: ScheduleRunsOn; linked: boolean }) {
  const [times, setTimes] = useState<ScheduleTimes | null>(null);
  // A time is read back as it's written: in words and its next few times, or why it can't be.
  const rule = linked ? null : when.rule;
  useEffect(() => {
    if (rule === null) return;
    let live = true;
    const t = setTimeout(() => {
      scheduleTimes(rule).then(
        (r) => live && setTimes(r),
        // The preview is a help, not the check: saving says what's wrong.
        () => live && setTimes(null),
      );
    }, 200);
    return () => {
      live = false;
      clearTimeout(t);
    };
  }, [rule]);

  return (
    <div className="ca-field">
      <input aria-label="Times" value={when.rule} spellCheck={false} onChange={(e) => setWhen({ kind: 'time', rule: e.target.value })} />
      <div className="ca-scheddlg-presets">
        {PRESETS.map((p) => (
          <button key={p} type="button" className="ca-linkbtn" onClick={() => setWhen({ kind: 'time', rule: p })}>
            {p}
          </button>
        ))}
      </div>
      <small className={times?.problem ? 'ca-form-error' : undefined}>
        {linked ? 'Times use the home machine’s clock.' : times?.problem ??
          (times && times.next.length > 0
            ? `${times.words}. Next: ${times.next.map((t) => new Date(t).toLocaleString(undefined, { weekday: 'short', month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' })).join(', ')}.`
            : `Weekdays 9:00, mon,thu 10:30, daily 6pm, every 2h, every 30m weekdays 09:00-18:00, monthly 1 9:00, once 2026-10-21 15:00, or cron 0 9 * * 1-5. On ${runsOn.kind === 'this' ? 'this machine’s clock' : 'each machine’s own clock'}.`)}
      </small>
    </div>
  );
}
