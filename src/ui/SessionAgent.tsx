// A session's account, model and effort, as one chip at the right of its box (SessionReply.tsx),
// beside Send: the agent menu's account lines and the rows under them (AgentMenu.tsx `AgentFoot`)
// in a box menu (ModelMenu.tsx `BoxMenu`), as the quick panel starts one with (asked 2026-10-19).
//
// What its menu has goes by what can be done with the session:
// - Running, its account's models where Codealong can switch them (one it runs, through its agent;
//   one whose terminal or background job's box it types into, by its harness's commands
//   (SessionReply.tsx `typesCommands`), `StartAccount.switchesModel` and
//   `switchesEffort`; one whose app goes on with it, through the app, `switchesInApp`), and the
//   levels under them, its own checked; a pick switches that session alone (send.rs
//   `switch_model`, `switch_effort`), on whichever device it's on.
// - Not running, what it goes on with (start.ts `resumeChoice`): its account's own model or one
//   of its models, the effort, and where it goes on, as a row under them; the box's placeholder
//   says what sending does then, and the send asks for it.
// - Every other signed-in account on this Mac (same harness or cross-provider), each listing its
//   default and models as the agent menu does: picking any model under another account opens a
//   quick confirmation modal (MoveAccount.tsx `MoveDialog`) explaining how moving across accounts
//   works before moving or handing off.
// With none of that, the chip only says the account, model and effort.

import { findIn } from '../find';
import { HARNESS_WORD } from '../harness';
import type { AccountMoves } from '../menus';
import { agentId, agentOptionWords, effortsForModel, effortStep, modelName, parseAgent, placeNote, placeTakesModel, resumeAccount, takesModel, withResumePlace, type ChosenStart, type ResumePicks } from '../start';
import { moveNowNote, switchPlaceNote } from '../switchPlace';
import type { Session, StartAccount, StartPlace } from '../types';
import { AgentFoot, levelFoot, type PlaceRow } from './AgentMenu';
import { BoxMenu } from './ModelMenu';
import type { PickerOption, PickerSection } from './Picker';
import { Icon } from './primitives';
import { AccountHead, accountOptions } from './StartControls';

/** A running session's switches: what Codealong can switch, and how. */
export interface LiveSwitch {
  switches: boolean;
  switchesEffort: boolean;
  /** Why it can't be switched now, as a sentence ends (`once its turn ends`), or null when it
   *  can: it waits on you, a switch is under way, or its turn runs where a command typed would
   *  wait for it. */
  busy: string | null;
  nextTurn: boolean;
  onSwitch: (model: string) => void;
  onEffort: (effort: string) => void;
}

/** What a session that isn't running goes on with: the picks and what they came to. */
export interface ResumeSwitch {
  picks: ResumePicks;
  chosen: ChosenStart;
  onPicks: (picks: ResumePicks) => void;
}

interface SessionAgentProps {
  session: Session;
  /** Its account, as start options list it, when they're read. */
  account: StartAccount | undefined;
  /** Every startable account on this Mac, so other accounts list all their models here too. */
  accounts?: StartAccount[];
  live?: LiveSwitch | null;
  resume?: ResumeSwitch | null;
  /** The accounts it can move or hand off to, and opening the quick confirmation dialog. */
  moves?: AccountMoves | null;
  onMove?: (to: string, model?: string | null, modelLabel?: string | null) => void;
  onDone: () => void;
}

/** A line that moves or hands off to another account: `:move:<account>` or `:move:<account>|<model>`,
 *  which no agent id can be, an account's name being letters, numbers, dots, dashes and underscores. */
const MOVE = ':move:';

/** Parses a move/handoff picker option id into its target account and optional model, or null for
 *  a line of the session's own account. */
export function parseMovePick(id: string): { account: string; model: string | null } | null {
  if (!id.startsWith(MOVE)) return null;
  const rest = id.slice(MOVE.length);
  const at = rest.indexOf('|');
  return at < 0 ? { account: rest, model: null } : { account: rest.slice(0, at), model: rest.slice(at + 1) || null };
}

/** A phrase as a sentence of its own: `once its turn ends` as `Once its turn ends`. */
function sentence(phrase: string): string {
  return phrase.charAt(0).toUpperCase() + phrase.slice(1);
}

/** Whether there's anything to pick for a session that isn't running: more than one place, or a
 *  model. */
export function offersResume(chosen: ChosenStart | null): chosen is ChosenStart {
  return !!chosen && (chosen.places.length > 1 || chosen.takesAModel);
}

export function SessionAgent({ session: s, account, accounts = [], live, resume, moves, onMove, onDone }: SessionAgentProps) {
  const resumed = resume && account ? resumeAccount(account) : null;
  const a = resumed ?? account;
  const models = a?.models ?? [];
  const efforts = resume ? resume.chosen.efforts : effortsForModel(a?.efforts ?? [], models, s.model, s.effort);
  // What it's on, or goes on with.
  const model = resume ? resume.chosen.modelShown : s.model ? modelName(s.model, models) : null;
  const effort = resume ? resume.chosen.effortNow : (s.effort ?? null);
  const detail = [model, effort].filter(Boolean).join(' · ') || null;
  const label = <span className="ca-account-name">{s.account}</span>;
  const title = `${s.account} (${HARNESS_WORD[s.harness]})`;

  // Its own account's lines.
  const own: PickerOption[] = [];
  let value: string | null = null;
  if (resume && a && resume.chosen.takesAModel) {
    value = resume.chosen.agentNow ?? agentId(a.name, null);
    own.push(...accountOptions(a, models, value, 'named', undefined, resume.chosen.ownModel));
  } else if (live?.switches && a) {
    // Only a model by its name: the account's own isn't one `/model` takes. The one it's on is
    // checked where the account lists it by the name its replies have.
    value = models.some((m) => m.id === s.model) ? agentId(a.name, s.model ?? null) : null;
    const busy = live.busy ? { disabled: true, title: sentence(live.busy) } : {};
    own.push(...accountOptions(a, models, value, 'none').map((o) => ({ ...o, ...busy, finer: o.finer?.map((f) => ({ ...f, ...busy })) })));
  }

  const sections: PickerSection[] = [];
  if (own.length > 0) sections.push({ key: s.account, head: <AccountHead name={s.account} detail={HARNESS_WORD[s.harness]} meters={null} note="Its account" now={0} />, options: own });
  for (const t of moves && onMove ? moves.targets : []) {
    const ta = accounts.find((x) => x.name === t.account && x.harness === t.harness);
    const idOf = (model: string | null) => `${MOVE}${t.account}|${model ?? ''}`;
    const opts: PickerOption[] = [];
    if (ta && takesModel(ta) && (ta.models ?? []).length > 0) {
      const line = (o: PickerOption): PickerOption => ({ ...o, text: `${o.text} move handoff`, disabled: false, finer: o.finer?.map(line) });
      opts.push(...accountOptions(ta, ta.models ?? [], null, 'named', idOf).map(line));
    } else {
      const said = ta ? agentOptionWords({ model: null }, ta, []) : null;
      opts.push({
        id: idOf(null),
        text: `${t.account} ${HARNESS_WORD[t.harness]} move handoff`,
        label: said?.label ?? (t.native ? 'Move it here' : t.account),
        detail: said?.detail ?? (t.native ? 'Move to this account' : 'Move with handoff brief'),
        lead: <span className="ca-picker-check" />,
      });
    }
    const note = t.account === moves?.suggested ? 'Has room · Moves session' : 'Moves session';
    sections.push({
      key: t.account,
      head: <AccountHead name={t.account} detail={HARNESS_WORD[t.harness]} meters={null} note={note} now={0} />,
      options: opts,
    });
  }

  // The rows under the lines: a running one's level, its own not among them, a pick switching it
  // and done with the menu; one that isn't running, the effort and where it goes on. A level that's
  // part of the model's name (`levelFoot`) is picked as the model is.
  const pickPlace = (place: StartPlace) => resume?.onPicks(withResumePlace(resume.picks, place));
  const resumeOn = (id: string) => {
    if (!resume) return;
    // A model is asked for on the command line or of Codealong's adapter, so a place that takes
    // none gives way to the default place that does.
    const place = parseAgent(id).model && resume.chosen.placeNow && !placeTakesModel(resume.chosen.placeNow, true) ? null : resume.picks.place;
    resume.onPicks({ ...resume.picks, agent: id, place });
  };
  const resumeLevels = resume && a && resume.chosen.takesAModel ? levelFoot(a, resume.chosen.effortModel, (m) => resumeOn(agentId(a.name, m))) : null;
  const liveFoot = (close: () => void) => {
    if (!live || live.busy || !a) return null;
    const levels = live.switches ? levelFoot(a, s.model ?? null, live.onSwitch) : null;
    const own = levels?.effort ?? (live.switchesEffort ? { efforts: efforts.map((e) => ({ id: e.id, label: e.id })), value: effort, running: true, harness: a.harness, model: s.model ?? null, onPick: (level: string | null) => void (level && level !== effort && live.onEffort(level)) } : null);
    if (!own) return null;
    const pick = (level: string | null) => {
      own.onPick(level);
      close();
    };
    return <AgentFoot effort={{ ...own, onPick: pick }} />;
  };
  const foot = resume ? (
    <AgentFoot
      // The levels as the chip says them (`xhigh`).
      effort={resumeLevels?.effort ?? (efforts.length > 0 && a ? { efforts: efforts.map((e) => ({ id: e.id, label: e.id })), value: resume.chosen.effortShown, onPick: (e) => resume.onPicks({ ...resume.picks, effort: e }), harness: a.harness, model: resume.chosen.effortModel } : null)}
      place={{ places: resume.chosen.places, value: resume.chosen.placeNow, onPick: pickPlace, resuming: true }}
    />
  ) : liveFoot(() => {}) ? (
    liveFoot
  ) : null;
  const hasFoot = resume ? efforts.length > 0 || !!resumeLevels || resume.chosen.places.length > 1 : !!foot;

  if (sections.length === 0 && !hasFoot) {
    return (
      <span className="ca-modelmenu-said" title={`${title}. ${effort ? 'The model and effort its latest reply came from' : 'The model its latest reply came from'}`}>
        {label}
        {detail && <span className="ca-modelmenu-detail">{detail}</span>}
      </span>
    );
  }
  const what = live ? (live.busy ? `Its account; its model and effort can be switched ${live.busy}` : live.nextTurn ? 'Its account, and its model and effort from its next turn' : 'Its account, model and effort, for this session alone') : 'Its account, and the model, effort and place it goes on with';
  return (
    <BoxMenu
      kind="model"
      sections={sections}
      value={value}
      icon={undefined}
      label={label}
      detail={detail}
      title={`${title}. ${what}`}
      placeholder="Account or model"
      foot={foot}
      onStep={resumeLevels?.step ?? (resume && efforts.length > 0 ? (delta) => resume.onPicks({ ...resume.picks, effort: effortStep(efforts, resume.picks.effort, delta) }) : undefined)}
      find={findIn}
      onPick={(id) => {
        const mv = parseMovePick(id);
        if (mv !== null) {
          const ta = accounts.find((x) => x.name === mv.account);
          const ml = mv.model ? modelName(mv.model, ta?.models ?? []) : null;
          onMove?.(mv.account, mv.model, ml);
          return;
        }
        const { model: picked } = parseAgent(id);
        if (resume) resumeOn(id);
        else if (picked) live?.onSwitch(picked);
      }}
      onDone={onDone}
    />
  );
}

/** The Runs in menu's Move now row's id, which no place has. */
const MOVE_NOW = 'move-now';

/** Where a session runs, or goes on, at the left of its box's foot. One that isn't running, whose
 *  account offers more than one place to go on in (`pick`, `resuming`), opens them from there, as
 *  a running one's mode does (ModeLabel.tsx `ModeMenu`): the same pick as its agent menu's Runs in
 *  row. A running or Codealong-hosted session (`switching`) opens the same menu to move where it
 *  runs: at once, or while it's `busy`, once it's free, to the place picked (`moving`), which Move
 *  now (`onNow`) makes at once, stopping it first. So does a new session's, before it's sent
 *  (NewSession.tsx). */
export function BoxPlace({
  icon,
  label,
  title,
  pick,
  onDone,
}: {
  icon: string;
  label: string;
  title: string;
  pick?: (Pick<PlaceRow, 'places' | 'value' | 'onPick' | 'resuming'> & { switching?: boolean; busy?: string | null; moving?: StartPlace | null; onNow?: () => void; disabled?: boolean }) | null;
  onDone?: () => void;
}) {
  if (pick && pick.places.length > 1) {
    const options: PickerOption[] = pick.places.map((p) => {
      const current = p.place === pick.value;
      const moving = pick.moving ?? null;
      const note = pick.switching ? switchPlaceNote(p.place, !!p.behind, current, pick.busy ?? null, moving) : placeNote(p.place, p.behind, pick.resuming);
      const mark = current ? 'check' : p.place === moving ? 'clock' : null;
      return {
        id: p.place,
        text: `${p.label} ${note}`,
        label: p.label,
        detail: note,
        lead: <span className="ca-picker-check">{mark ? <Icon name={mark} size={14} /> : null}</span>,
        disabled: pick.switching && !current && !!pick.disabled,
      };
    });
    const movingTo = pick.switching && pick.moving ? pick.places.find((p) => p.place === pick.moving) : undefined;
    // Picked while it's busy, a place waits for it to be free; Move now goes there at once.
    const now: PickerOption[] = movingTo && pick.onNow ? [{ id: MOVE_NOW, text: `Move now ${movingTo.label}`, label: `Move to ${movingTo.label} now`, detail: moveNowNote(pick.busy ?? null), lead: <span className="ca-picker-check" /> }] : [];
    const chipTitle = pick.switching
      ? movingTo
        ? `${title}. Moves to ${movingTo.label} ${pick.busy ?? 'once it’s free'}`
        : pick.busy
          ? `${title}. Pick where it runs: it moves there ${pick.busy}`
          : `${title}. Switch where it runs`
      : `${title}. Pick where it ${pick.resuming ? 'goes on' : 'starts'}`;
    return (
      <BoxMenu
        kind="place"
        sections={now.length ? [{ key: 'places', options }, { key: 'now', options: now }] : [{ key: 'places', options }]}
        value={pick.value}
        icon={icon}
        iconSize={12}
        label={movingTo ? `${label} → ${movingTo.label}` : label}
        title={chipTitle}
        disabled={pick.disabled}
        placeholder="Runs in"
        onPick={(id) => {
          if (id === MOVE_NOW) return pick.onNow?.();
          if (pick.switching && id === pick.value && !pick.moving) return;
          pick.onPick(id as StartPlace);
        }}
        onDone={() => onDone?.()}
      />
    );
  }
  return (
    <span className="ca-boxplace" title={title}>
      <Icon name={icon} size={12} />
      <span>{label}</span>
    </span>
  );
}
