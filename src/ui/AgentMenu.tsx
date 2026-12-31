// An account with a model of its and an effort, picked under one chip: the agent menu's accounts
// with their models (StartControls.tsx `agentMenuSections`) and the rows under them
// (`AgentFoot`), in a box menu (ModelMenu.tsx `BoxMenu`). It's every chip that picks an account
// and what it runs on: each member of a routing group and what adds one (SettingsDialog.tsx
// `RoutingPane`), an automation's agent (AgentPromptBox.tsx), and who answers questions about a PR
// (PrBox.tsx), the last two with Auto and the routing groups over the accounts (`AutoOffer`). The
// quick panel's agent chip opens the same sections and rows in a picker of its own, which its keys
// drive, and a session's box has its own chip (SessionAgent.tsx) with the same lines and rows,
// what its menu offers going by what can be done with the session, another account being a move.
//
// No model is Auto's: the account's own, or the best other with room once that one's own limit is
// nearly used (start.ts `autoModel`, start.rs `auto_model`), so its line says Auto.
//
// The rows under the lines are the effort (StartControls.tsx `EffortFoot`), or the levels a model
// comes in where its harness names them so (`levelFoot`, modelLines.ts), and, where a start picks
// one, where it runs (`PlaceRow`): each account has a place its sessions start in (its `start` in
// config.toml, Settings › Accounts), which a start goes by unless another is picked for it alone;
// Make default, offered once another is, keeps it as the account's (asked 2026-10-19). At that
// row's end, where nothing of the session's own opens (in the background, in Codealong), is the
// quick panel's switch for showing it in the main window as it starts (`ShowRow`, newSession.ts
// `showsStart`).

import { useMemo, type ComponentProps } from 'react';
import { findIn } from '../find';
import { HARNESS_WORD } from '../harness';
import { levelsOf, levelStep } from '../modelLines';
import { opensNothing } from '../newSession';
import { keysIn } from '../platform';
import { agentChipWords, agentId, agentOptions, autoPick, effortsForModel, effortStep, isAuto, isGroup, modelName, ownModels, parseAgent, pickFromGroup, placeNote, takesModel, type ModelOption } from '../start';
import type { Lane, RoutingGroup, StartAccount, StartPlace, Usage } from '../types';
import { BoxMenu } from './ModelMenu';
import type { PickerSection } from './Picker';
import { cx, Icon, Kbd, Seg } from './primitives';
import { agentMenuSections, EffortFoot } from './StartControls';

/** Where a start runs, among the places its account offers (`places`, each a Seg option with what
 *  it is on hover), and the accounts' own place (`usual`): where they start unless another is
 *  picked, which Make default sets to the one picked (`onKeep`). No `usual` where it isn't this
 *  Mac's to keep (a start on another Mac). */
export interface PlaceRow {
  places: StartAccount['places'];
  /** The quick panel alone can hand this start to another local app. */
  app?: { name: string; selected: boolean; title: string; why: string | null; pick: () => void } | null;
  value: StartPlace | null;
  onPick: (place: StartPlace) => void;
  /** Whether it goes on in a place rather than starts there (a resume), as `placeNote` says it. */
  resuming?: boolean;
  /** ← → step it (the menu opened for it, ⌘O) rather than the effort. */
  stepped?: boolean;
  usual?: {
    /** Every account Make default would set starts in the one picked already (start.ts `keptAt`). */
    kept: boolean;
    /** Whose it is, as the button says it: an account's name, or `their` for several. */
    whose: string;
    onKeep: () => void;
  };
  /** The quick panel's switch for showing the session in the main window as it starts, offered
   *  where the place picked opens nothing of its own (`[sessions] show_started`). */
  shows?: ShowRow;
}

export interface ShowRow {
  on: boolean;
  onFlip: (on: boolean) => void;
}

/** The rows under an agent menu's lines: its effort and where it runs, either left out where
 *  there's none to pick. */
export function AgentFoot({ effort, place }: { effort?: ComponentProps<typeof EffortFoot> | null; place?: PlaceRow | null }) {
  const app = place?.app;
  const placed = place && (place.places.length > 1 || app) ? place : null;
  const shows = !app?.selected && place?.shows && opensNothing(place.value) ? place.shows : null;
  if ((!effort || effort.efforts.length === 0) && !placed && !shows) return null;
  const kept = app?.selected ? null : placed?.usual;
  return (
    <div className="ca-picker-foot-rows">
      {effort && effort.efforts.length > 0 && (
        <div className="ca-picker-foot-row">
          <EffortFoot {...effort} keys={effort.keys !== false && !placed?.stepped} />
        </div>
      )}
      {(placed || shows) && (
        <div className="ca-picker-foot-row">
          <span className="ca-picker-foot-label">Runs in</span>
          {placed ? (
            <Seg
              label="Runs in"
              options={[
                ...placed.places.map((p) => ({ id: p.place, label: p.label, title: placeNote(p.place, p.behind, placed.resuming) })),
                ...(app ? [{ id: 'app' as const, label: app.name, title: app.title }] : []),
              ]}
              value={app?.selected ? 'app' : placed.value}
              keepsFocus
              onPick={(p) => (p === 'app' ? app?.pick() : placed.onPick(p))}
            />
          ) : (
            <span className="ca-effort-said">{place?.places.find((p) => p.place === place.value)?.label}</span>
          )}
          {shows && <ShowButton {...shows} />}
          {placed?.stepped && <Kbd keys={['←', '→']} />}
          {app?.selected && app.why && <span className="ca-picker-foot-note" title={app.why}>{app.why}</span>}
          {kept && placed?.value && !kept.kept && (
            <button type="button" className="ca-linkbtn ca-picker-foot-note" title={`Start ${kept.whose === 'their' ? 'their' : `${kept.whose}’s`} sessions here unless you pick another`} onMouseDown={(e) => e.preventDefault()} onClick={kept.onKeep}>
              Make default
            </button>
          )}
        </div>
      )}
    </div>
  );
}

/** The quick panel's switch for showing the session as it starts, at the end of where it runs: a
 *  quiet setting of the place's, seldom flipped, so an eye that says itself on hover. The menu
 *  keeps the keyboard. */
function ShowButton({ on, onFlip }: ShowRow) {
  return (
    <button type="button" className={cx('ca-picker-foot-show', on && 'is-on')} aria-pressed={on} aria-label="Show it as it starts" title={keysIn(`Show it as it starts: ${on ? 'on' : 'off'}\nBrings Codealong’s window forward on the new session as it starts, rather than leave it in the list. ⌥⌘⏎ does the other for one start.`)} onMouseDown={(e) => e.preventDefault()} onClick={() => onFlip(!on)}>
      <Icon name="eye" size={14} />
    </button>
  );
}

/** The effort row for an account whose models come in levels, as their names have them, rather
 *  than take an effort beside the model (`levelsOf`): each level is a model of its own, which
 *  `onModel` picks, and `step` is ← →'s. Null for any other. */
export function levelFoot(a: StartAccount | undefined, model: string | null, onModel: (model: string) => void): { effort: ComponentProps<typeof EffortFoot>; step: (delta: -1 | 1) => void } | null {
  const levels = a && !a.efforts?.length ? levelsOf(a.models ?? [], model) : [];
  if (!a || levels.length === 0) return null;
  const pick = (to: string | null | undefined) => to && to !== model && onModel(to);
  return {
    effort: { efforts: levels, value: levels.find((l) => l.model === model)?.id ?? null, onPick: (id) => pick(levels.find((l) => l.id === id)?.model), harness: a.harness, model, running: true },
    step: (delta) => pick(levelStep(levels, model, delta)),
  };
}

/** An account, its model (null for Auto's, or the account's own) and its effort (null for the
 *  account's own). Where Auto and the routing groups are offered (`AutoOffer`), `account` can be
 *  `AUTO` or a group's name, with no model or effort of its own. */
export interface AgentPick {
  account: string;
  model: string | null;
  effort: string | null;
}

/** Auto and the routing groups, offered over the accounts: by an automation's agent
 *  (AgentPromptBox.tsx) and by who answers questions about a PR (PrBox.tsx). An account's own
 *  model is its default there, Auto being a line of its own. */
export interface AutoOffer {
  /** What Auto means here, on its line. */
  title: string;
  /** What the chip says Auto or a group starts where that isn't one account for every run
   *  (another harness than each PR's session's); else the account it would start now. */
  says?: string;
  groups?: RoutingGroup[];
  /** The routing group Auto goes through (`[routing] auto`), when set. */
  group?: RoutingGroup | null;
  /** Recent lanes, so alternate-harness and round-robin groups reflect recent starts. */
  lanes?: Lane[];
}

export interface AgentMenuProps {
  /** The accounts it offers, as start options list them. */
  accounts: StartAccount[];
  usage: Usage[];
  now: number;
  /** The pick the chip says and the menu checks, with its effort row; null for none yet. */
  value: AgentPick | null;
  /** Auto and the routing groups first, where they're offered. */
  auto?: AutoOffer;
  /** What the chip says, and its icon, with no pick. */
  label?: string;
  icon?: string;
  title: string;
  disabled?: boolean;
  /** Opens under the chip, where what scrolls cuts off the room above it (Settings). */
  down?: boolean;
  onPick: (pick: AgentPick) => void;
  /** The menu closed, picked or not: a box takes the keyboard back. */
  onDone?: () => void;
}

const AUTO_SAYS = 'Its default, or the next best once its own limit is nearly used';

/** The agent menu's account lines, each account's own model said as Auto's: a line of its own,
 *  since another model may be what it comes to. */
export function agentPickSections(accounts: StartAccount[], usage: Usage[], now: number, chosen: string | null): PickerSection[] {
  const models = allModels(accounts);
  return agentMenuSections(agentOptions(accounts, models, null), accounts, null, usage, models, now, chosen, '', [], [], 'auto').map((s) => ({
    ...s,
    options: s.options.map((o) => {
      const { choice, model } = parseAgent(o.id);
      const a = accounts.find((x) => x.name === choice);
      if (model !== null || !a || !takesModel(a)) return o;
      // Found by its model's name only after that model's own line, which asks for it by name.
      const name = a.defaultModel ? modelName(a.defaultModel, ownModels(a, models)) : null;
      return { ...o, text: `${a.name} ${HARNESS_WORD[a.harness]} auto default`, also: name ? `${a.defaultModel} ${name}` : undefined, label: 'Auto', detail: name ? `${name}, or the next best` : AUTO_SAYS, title: AUTO_SAYS };
    }),
  }));
}

/** Every account's models, each once. */
function allModels(accounts: StartAccount[]): ModelOption[] {
  return accounts.flatMap((a) => a.models ?? []).filter((m, i, all) => all.findIndex((x) => x.id === m.id) === i);
}

export function AgentMenu({ accounts, usage, now, value, auto, label = 'Account or model', icon, title, disabled, down, onPick, onDone }: AgentMenuProps) {
  const models = useMemo(() => allModels(accounts), [accounts]);
  const groups = auto?.groups;
  const autoGroup = auto?.group;
  const lanes = auto?.lanes;
  const offers = !!auto;
  const autoTitle = auto?.title ?? '';
  // Whom Auto would start now, where it's offered.
  const pick = useMemo(() => (offers ? autoPick(accounts, usage, now, null, autoGroup, lanes) : null), [offers, accounts, usage, now, autoGroup, lanes]);
  const group = value ? isGroup(value.account, groups) : undefined;
  const automatic = !!value && (isAuto(value.account) || !!group);
  const chosen = value ? agentId(value.account, value.model, groups) : null;
  const sections = useMemo(
    () => (offers ? agentMenuSections(agentOptions(accounts, models, pick, groups, usage, now, lanes), accounts, pick, usage, models, now, chosen, autoTitle, groups, lanes) : agentPickSections(accounts, usage, now, chosen)),
    [offers, accounts, models, pick, groups, usage, now, lanes, chosen, autoTitle],
  );
  // Auto and a group say whom they'd start now, and an account its own model: its default where
  // Auto is a line of its own, else Auto's.
  const picked = group ? pickFromGroup(group, accounts, usage, now, null, null, lanes) : value && isAuto(value.account) ? pick : null;
  const a = accounts.find((x) => x.name === (automatic ? picked?.account : value?.account));
  const modelForEffort = value?.model ?? a?.defaultModel ?? null;
  const efforts = effortsForModel(a?.efforts ?? [], ownModels(a, models), modelForEffort, value?.effort);
  const named = automatic ? (picked?.model ?? null) : (value?.model ?? null);
  const said = value
    ? agentChipWords({
        auto: !!value && isAuto(value.account),
        group: group?.name ?? null,
        account: a?.name ?? (automatic ? null : value.account),
        accounts: accounts.length,
        remote: null,
        model: named ? modelName(named, ownModels(a, models)) : !offers && a && takesModel(a) ? 'Auto' : null,
        effortWord: value.effort ? (efforts.find((e) => e.id === value.effort)?.label ?? value.effort) : null,
      })
    : null;
  // Auto and a group take the effort of whom they start: only an account has one picked here.
  const levels = value && !automatic ? levelFoot(a, modelForEffort, (model) => onPick({ ...value, model })) : null;
  const foot = levels ? (
    <AgentFoot effort={levels.effort} />
  ) : value && !automatic && a && efforts.length > 0 ? (
      <AgentFoot
        effort={{
          efforts,
          allEfforts: a.efforts,
          value: value.effort,
          onPick: (effort) => onPick({ ...value, effort }),
          harness: a.harness,
          model: value.model ?? a.defaultModel,
          defaultEffort: a.defaultEffort,
          defaultEffortFrom: a.defaultEffortFrom,
          accountName: a.name,
        }}
      />
    ) : null;
  const step = value && foot && !levels ? (delta: -1 | 1) => onPick({ ...value, effort: effortStep(efforts, value.effort, delta) }) : levels?.step;
  return (
    <BoxMenu
      kind="model"
      sections={sections}
      value={chosen}
      icon={automatic ? 'sparkles' : value ? undefined : icon}
      label={said?.label ?? label}
      detail={value && !automatic && !a ? 'Not an account that can start here' : automatic && auto?.says ? auto.says : [said?.detail, said?.effort].filter(Boolean).join(' · ') || null}
      title={title}
      disabled={disabled}
      placeholder="Account or model"
      foot={foot}
      onStep={step}
      find={findIn}
      onPick={(id) => {
        const { choice, model } = parseAgent(id);
        // Another account takes its own effort; another model of the same keeps the one set while it takes it.
        const nextAcct = accounts.find((x) => x.name === choice);
        const nextLevels = effortsForModel(nextAcct?.efforts ?? [], ownModels(nextAcct, models), model ?? nextAcct?.defaultModel);
        const kept = choice === value?.account && !automatic && value?.effort && nextLevels.some((e) => e.id === value.effort) ? value.effort : null;
        onPick({ account: choice, model, effort: kept });
      }}
      onDone={onDone ?? (() => {})}
      down={down}
    />
  );
}
