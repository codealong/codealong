// The rules for starting a session from the quick panel: what the agent menu offers (Auto, the
// routing groups, and every account on every model it can start on), and where each choice can
// open. Whom Auto and a group start is the engine's to say (start/groups.rs), for a window as for
// `codealong start`: start/auto.ts reads its answer.

import { resetsPhrase } from './format';
import { HARNESS_WORD } from './harness';
import { GENERAL_CHAT } from './quick';
import { opensNothing } from './newSession';
import { failedNotice } from './notices';
import { errorText } from './report';
import { readStored, writeStored, type Codec } from './stored';
import { AUTO, isAuto, isGroup, modelFamily, offersModel, pickFromGroup, startable, type Choice } from './start/auto';
import type { AutoPick, Harness, Lane, Notice, ResumeIn, ResumeModes, RoutingGroup, Session, SessionMode, StartAccount, StartOptions, StartPlace, Usage } from './types';

export { AUTO, autoGroupIn, autoPick, autoPicksIn, autoPicksThere, BUFFER, isAuto, isGroup, metersFor, modelFamily, pickFromGroup, stoppedGroup, withGroupRenamed, type Choice } from './start/auto';

/** The notice while where each account can start a session can't be read (the main window's
 *  Review with and the quick panel ask), which ends once it's read. */
export const START_OPTIONS_NOTICE = 'start-options';
export function startOptionsFailed(e: unknown): Notice {
  return failedNotice(START_OPTIONS_NOTICE, 'Can’t read where sessions start', 'Couldn’t read where each account can start a session, so the last answer read stands', e);
}

/** What the quick panel says when Make default couldn't save the place as its accounts' `start`
 *  (`keepPlaceFor`): asked for there, so said there rather than as a notice. */
export function keepPlaceFailed(e: unknown): string {
  return `Couldn’t make it the default in config.toml: ${errorText(e)}`;
}

/** The choices the sheet lists: Auto when there's more than one account to choose between, or it
 *  goes by a group whose accounts can't start now (`stopped`, auto.ts `stoppedGroup`), any routing
 *  groups, then every account. */
export function choices(accounts: StartAccount[], pick: AutoPick | null, groups: RoutingGroup[] = [], stopped = false): Choice[] {
  return [...(offersAuto(accounts, pick, stopped) ? [AUTO] : []), ...groups.map((g) => g.name), ...accounts.map((a) => a.name)];
}

function offersAuto(accounts: StartAccount[], pick: AutoPick | null, stopped: boolean): boolean {
  return stopped || (!!pick && startable(accounts).length > 1);
}

/** Where a choice can open. Auto or a routing group opens where the account it picks can. */
export function placesFor(choice: Choice | null, accounts: StartAccount[], pick: AutoPick | null, groups: RoutingGroup[] = []): StartAccount['places'] {
  const name = accountFor(choice, pick, groups, accounts);
  return accounts.find((a) => a.name === name)?.places ?? [];
}

/** The account a choice starts right now. */
export function accountFor(choice: Choice | null, pick: AutoPick | null, groups: RoutingGroup[] = [], accounts: StartAccount[] = []): string | null {
  if (!choice) return null;
  if (isAuto(choice)) return pick?.account ?? null;
  const g = isGroup(choice, groups);
  if (g) return pickFromGroup(g, accounts)?.account ?? null;
  return choice;
}

/** The choice the panel opens with: `wanted` (what a failed start had) while it's still
 *  offered, else the first on the list that can start a session, which is Auto where there's one.
 *  Auto too where its group can't start now (`stopped`): the first account on the list may be one
 *  that group is there to keep the work off. */
export function initialChoice(accounts: StartAccount[], pick: AutoPick | null, wanted: Choice | undefined, groups: RoutingGroup[] = [], stopped = false): Choice | null {
  const offered = choices(accounts, pick, groups, stopped).filter((c) => placesFor(c, accounts, pick, groups).length > 0);
  if (wanted && offered.includes(wanted)) return wanted;
  return stopped ? AUTO : (offered[0] ?? null);
}

/** A model as `--model` takes it, and what menus call it (start.rs's CLAUDE_MODELS). */
export interface ModelOption {
  id: string;
  label: string;
  /** Effort levels this model accepts when narrower than its account's list (Codex's
   *  `supported_reasoning_levels`). Empty or absent means the account's full list applies. */
  efforts?: string[];
}

/** One line of the agent menu: Auto, a routing group, or an account on a model. */
export interface AgentOption {
  /** `auto`, a routing group name, or `<account>|<model>` with no model for the account's own default. */
  id: string;
  choice: Choice;
  /** Null for the account's default model (or the one its app picks). */
  model: string | null;
}

export function agentId(choice: Choice, model: string | null, groups: RoutingGroup[] = []): string {
  return isAuto(choice) || isGroup(choice, groups) ? choice : `${choice}|${model ?? ''}`;
}

/** The choice and model an agent menu id stands for. Account names and models have no `|`. */
export function parseAgent(id: string): { choice: Choice; model: string | null } {
  if (isAuto(id)) return { choice: id, model: null };
  const at = id.indexOf('|');
  return at < 0 ? { choice: id, model: null } : { choice: id.slice(0, at), model: id.slice(at + 1) || null };
}

/**
 * The accounts with what each one's command line takes: its own lists where its Mac sends them,
 * and for a Mac whose Codealong lists only Claude Code's, those for its Claude Code accounts
 * and nothing for the rest.
 */
export function withLists(o: StartOptions): StartAccount[] {
  return o.accounts.map((a) => {
    const claude = a.harness === 'claude';
    return { ...a, models: a.models ?? (claude ? o.claudeModels : []), efforts: a.efforts ?? (claude ? (o.claudeEfforts ?? []) : []), worktree: a.worktree ?? claude };
  });
}

/** Whether Codealong can ask an account for a model: its harness lists some (`models`; an
 *  account without the list is Claude Code's if it takes any), and only on the command line.
 *  The apps pick their own. */
export function takesModel(a: StartAccount | undefined): boolean {
  return !!a && (a.models ? a.models.length > 0 : a.harness === 'claude') && a.places.some((p) => p.place === 'terminal');
}

/** What the agent menu lists: Auto when it's offered, any routing groups that can start here,
 *  then every account, on its own default and, where Codealong can ask for one, on each of its
 *  models (`models` for an account that came without its own list). */
export function agentOptions(accounts: StartAccount[], models: ModelOption[], pick: AutoPick | null, groups: RoutingGroup[] = [], stopped = false): AgentOption[] {
  const out: AgentOption[] = offersAuto(accounts, pick, stopped) ? [{ id: AUTO, choice: AUTO, model: null }] : [];
  for (const g of groups) {
    if (pickFromGroup(g, accounts)) out.push({ id: g.name, choice: g.name, model: null });
  }
  for (const a of accounts) {
    out.push({ id: agentId(a.name, null), choice: a.name, model: null });
    if (takesModel(a)) for (const m of a.models ?? models) out.push({ id: agentId(a.name, m.id), choice: a.name, model: m.id });
  }
  return out;
}

/** The models to name an account's by: its own list, else those every account lists between them
 *  (an account from a Mac that sends none). */
export function ownModels(a: StartAccount | undefined, all: ModelOption[]): ModelOption[] {
  return a?.models?.length ? a.models : all;
}

/** The effort levels `model` accepts among `efforts` (the account's list): narrowed to the
 *  model's own `efforts` when `models` lists them (Codex's `supported_reasoning_levels`),
 *  always keeping `keep` (e.g. a live session's current effort) if present in `efforts`. */
export function effortsForModel(
  efforts: readonly { id: string; label: string }[],
  models: readonly ModelOption[],
  model: string | null | undefined,
  keep?: string | null,
): { id: string; label: string }[] {
  if (efforts.length === 0) return [];
  const allowed = model ? models.find((m) => m.id === model)?.efforts : undefined;
  if (!allowed?.length) return [...efforts];
  const filtered = efforts.filter((e) => allowed.includes(e.id) || (keep != null && e.id === keep));
  return filtered.length > 0 ? filtered : [...efforts];
}

/** The nearest level in `supported` to `effort` along `all` (ordered lowest first): `effort`
 *  itself when supported, else the nearest level below it (`persistent`/`ultra` → `max` on Luna),
 *  else the nearest above; null when `effort` is empty or unknown in both lists. Mirrors
 *  `codex/models.rs::nearest_effort`. */
export function nearestEffort(
  all: readonly { id: string }[],
  supported: readonly { id: string }[],
  effort: string | null | undefined,
): string | null {
  const level = effort?.trim();
  if (!level) return null;
  if (supported.some((e) => e.id === level)) return level;
  const at = all.findIndex((e) => e.id === level);
  if (at < 0) return null;
  for (let i = at - 1; i >= 0; i--) {
    if (supported.some((e) => e.id === all[i].id)) return all[i].id;
  }
  for (let i = at + 1; i < all.length; i++) {
    if (supported.some((e) => e.id === all[i].id)) return all[i].id;
  }
  return null;
}

/** The effective default effort for a model whose supported levels are `modelEfforts`:
 *  - When `defaultEffort` is supported by the model, returns it as-is.
 *  - When Codealong supplies it (`account` or `harness`), `start_at` resolves it through
 *    `nearest_effort`, so return `nearestEffort(allEfforts, modelEfforts, defaultEffort)`.
 *  - When the harness's own config supplies an unsupported level (`native`), Codealong passes no
 *    override and the harness chooses, so return null to omit a misleading parenthetical. */
export function defaultEffortForModel(
  allEfforts: readonly { id: string }[],
  modelEfforts: readonly { id: string }[],
  defaultEffort: string | null | undefined,
  defaultEffortFrom?: string | null,
): string | null {
  const level = defaultEffort?.trim();
  if (!level) return null;
  if (modelEfforts.some((e) => e.id === level)) return level;
  if (defaultEffortFrom === 'account' || defaultEffortFrom === 'harness') {
    return nearestEffort(allEfforts, modelEfforts, level);
  }
  return null;
}

/** How an effort word reads on a chip or card: `Persistent` (a mode, not an effort depth),
 *  else `<word> effort`. */
export function effortPhrase(word: string): string {
  return word.toLowerCase() === 'persistent' ? 'Persistent' : `${word} effort`;
}

/**
 * A model the way you'd say it: an alias by its label, shortened (`opus[1m]` is Opus 1M), a
 * full name by family and version (`claude-fable-5-1[1m]` is Fable 5.1 1M), anything else as
 * written.
 */
export function modelName(model: string, models: ModelOption[]): string {
  const known = models.find((m) => m.id === model);
  if (known) return known.label.split(':')[0].replace(/ \(1M context\)$/, ' 1M');
  const long = /\[1m\]$/i.test(model);
  const base = model.replace(/\[1m\]$/i, '');
  const m = /^claude-([a-z]+)-(\d+)(?:-(\d{1,2}))?(?:-\d{8})?$/i.exec(base);
  const name = m ? `${m[1][0].toUpperCase()}${m[1].slice(1)} ${m[2]}${m[3] ? `.${m[3]}` : ''}` : base;
  return long ? `${name} 1M` : name;
}

/** The place an account's `start` setting names; for Auto or a routing group, the one the account it picks names. */
export function settledPlace(choice: Choice | null, accounts: StartAccount[], pick: AutoPick | null, groups: RoutingGroup[] = []): StartPlace | null {
  const name = accountFor(choice, pick, groups, accounts);
  return accounts.find((a) => a.name === name)?.chosen ?? null;
}

/** The accounts a start in `place` keeps it for as their `start` (start.rs `keep_place`): the
 *  account chosen, or for Auto (`autoPicks`, where it starts) or a routing group every account it
 *  picks among that can start there, so whichever it picks next, and `codealong start` on auto,
 *  opens there too. An account only left once those are out of room (`AutoPick::fallback`) isn't
 *  one of them. */
export function keepPlaceFor(choice: Choice | null, accounts: StartAccount[], place: StartPlace, groups: RoutingGroup[] = [], autoPicks: readonly AutoPick[] = []): string[] {
  if (!choice) return [];
  const picks = isAuto(choice) ? autoPicks : isGroup(choice, groups)?.picks;
  const names = picks || isGroup(choice, groups) ? (picks ?? []).filter((p) => !p.fallback).map((p) => p.account) : [choice];
  return names.filter((n) => accounts.find((a) => a.name === n)?.places.some((p) => p.place === place));
}

/** Whether every account named (`keepPlaceFor`'s) starts in `place` already, by its `start` or,
 *  without one, its first place: Make default would change none of them. */
export function keptAt(names: string[], accounts: StartAccount[], place: StartPlace): boolean {
  return names.length > 0 && names.every((n) => {
    const a = accounts.find((x) => x.name === n);
    return !!a && (a.chosen ?? a.places[0]?.place) === place;
  });
}

/** The place `delta` along from `place` among `places`, kept within them: ← and → in the agent
 *  menu opened for where it runs (⌘O). */
export function placeStep<T extends string>(places: { place: T }[], place: T | null, delta: -1 | 1): T | null {
  const at = places.findIndex((p) => p.place === place);
  return places[Math.min(places.length - 1, Math.max(0, (at < 0 ? 0 : at) + delta))]?.place ?? null;
}

/** `o` with `place` as the `start` of the accounts named, as reading them again would have it
 *  once `keepPlaceFor`'s are saved. */
export function withChosen(o: StartOptions, names: string[], place: StartPlace): StartOptions {
  return { ...o, accounts: o.accounts.map((a) => (names.includes(a.name) ? { ...a, chosen: place } : a)) };
}

/** Whether a place starts the account's command, which takes a model and --worktree. */
export function onCommandLine(place: StartPlace): boolean {
  return place === 'terminal' || place === 'background';
}

/** Whether a start there, or a resume, takes the model you pick: the command line, or the adapter;
 *  and for a start, the Codex app, whose thread Codealong makes on it (codex/mod.rs
 *  `start_in_app`). A resume there goes as the app's own box sends it. */
export function placeTakesModel(place: StartPlace, resuming = false): boolean {
  return onCommandLine(place) || place === 'codealong' || (place === 'codex-app' && !resuming);
}

/** A place's title in the agent menu's Runs in row (AgentMenu.tsx `AgentFoot`): what it is beyond
 *  its name, and that an app goes on its own model, as a model picked gives way there. */
export function placeNote(place: StartPlace, behind = false, resuming = false): string {
  switch (place) {
    case 'terminal':
      return 'A new tab, in front';
    case 'background':
      return behind ? 'A tab behind your windows' : 'No window; attach a terminal any time';
    case 'codealong':
      return 'Its panel here takes your replies';
    default:
      return placeTakesModel(place, resuming) ? 'A new thread there, on the model picked' : 'On the app’s own model';
  }
}

/** Why nothing starts where Auto or a group is picked and has no account: none of the group's can
 *  (`stopped`, the group Auto goes by). Null while an account is, or none is listed yet. */
export function nobodyWhy(c: Pick<ChosenStart, 'autoFor' | 'choice' | 'account'>, stopped: string | null): string | null {
  const group = isAuto(c.choice) ? stopped : c.choice;
  return c.autoFor && !c.account && group ? `No account in ${group} can start a session now. Pick an account to start on that one.` : null;
}

/** What a start names as having picked its account (`StartSpec::picked_by`), so the engine can see
 *  it may still go there: Auto or a routing group, and nothing for an account you picked. */
export function pickedBy(c: Pick<ChosenStart, 'autoFor' | 'choice' | 'suggestedBy'>): string | undefined {
  return c.suggestedBy ?? ((c.autoFor && c.choice) || undefined);
}

/** The effort row's Default, picked: the account's own level, over the one a routing group's
 *  member names, which an effort not picked (null) takes. */
export const OWN_EFFORT = 'own';

/** What's picked in the quick panel's agent menu and its places, null for nothing picked. */
export interface StartPicks {
  /** An agent menu id (`agentId`). */
  agent: string | null;
  /** A level picked, `OWN_EFFORT`, or null for none picked. */
  effort: string | null;
  place: StartPlace | null;
  newWorktree: boolean;
  /** Auto or the group that picked `agent` for you, which a suggested start comes with. */
  pickedBy?: string;
  /** A configured local app accepts model and effort directly, regardless of the account's default place. */
  inApp?: boolean;
  /** A resume's picks (`resumeChoice`), which an app takes no model for (`placeTakesModel`). */
  resuming?: boolean;
  /** For `resuming`: the session's current model, which Codealong keeps when resuming in
   *  Codealong without an explicit model (`start.rs::resume_at`, `runs_on`). */
  sessionModel?: string | null;
}

/** What the picks come to among what's offered: the account a start runs, where, on which model
 *  and effort, and whether its harness makes the new worktree. */
export interface ChosenStart {
  /** The agent menu's line that's chosen: the one picked while it's offered, else the first. */
  agentNow: string | null;
  choice: Choice | null;
  /** The model picked with the account; null for its own. */
  chosenModel: string | null;
  autoFor: boolean;
  /** `StartPicks.pickedBy`, with the agent it picked. */
  suggestedBy?: string;
  account: string | null;
  accountInfo: StartAccount | undefined;
  harness: Harness | null;
  /** The places it can open in: only those that take a model, once a model or effort is picked. */
  places: StartAccount['places'];
  placeNow: StartPlace | null;
  makesWorktree: boolean;
  /** True when Codealong itself creates the worktree (rather than the harness's CLI flag). */
  codealongMakesWorktree: boolean;
  inNewWorktree: boolean;
  /** The main checkouts a session started there moves out of before it changes anything
   *  (quick.ts `startLaneIn`). */
  isolatesIn: string[];
  takesAModel: boolean;
  /** The model asked for: Auto's pick, or the one picked, where the place takes one. */
  modelNow: string | null;
  defaultModel: string | null;
  /** What asking for none comes to: the account's default, or for a session that goes on in
   *  Codealong, the one it ran on. */
  ownModel: string | null;
  /** What it starts on: the model asked for, else the account's own, where the place takes one. */
  startsOn: string | null;
  /** The model the effort row speaks of. */
  effortModel: string | null;
  /** The levels the effort row offers: its account's. */
  efforts: { id: string; label: string }[];
  /** The level the effort row has checked: the one picked, else the one a group's member names;
   *  null for Default. */
  effortShown: string | null;
  effortNow: string | null;
  effortWord: string | null;
  /** What the agent chip says of the model (`modelWords`). */
  modelShown: string | null;
}

function pickPlace(list: readonly { place: StartPlace }[], preferred: StartPlace | null | undefined, fallback: () => StartPlace | undefined): StartPlace | null {
  if (preferred && list.some((x) => x.place === preferred)) return preferred;
  const fb = fallback();
  return (fb && list.some((x) => x.place === fb) ? fb : list[0]?.place) ?? null;
}

function isAcceptedAgent(id: string, agents: readonly AgentOption[], accounts: readonly StartAccount[], groups: RoutingGroup[]): boolean {
  // A group picked stays picked while none of its accounts can start: it starts nothing then.
  if (agents.some((o) => o.id === id) || isGroup(id, groups)) return true;
  const { choice: c, model: m } = parseAgent(id);
  const a = accounts.find((x) => x.name === c);
  return !!a && a.places.length > 0 && (!m || (takesModel(a) && offersModel(a, m)));
}

/**
 * What `picks` come to, given the accounts and what the agent menu offers (`agentOptions`, with
 * Auto's `pick` and the `first` choice). A choice with no place of its own picked opens where its
 * account's settings say, else where it last opened (`lastPlace`, read only then), else in the
 * first place it can. A model or an effort is asked for on the command line or of Codealong's
 * adapter, so picking one leaves only those places; the effort goes wherever the model does, to
 * a harness that takes one, except to Haiku.
 */
export function startChoice(
  accounts: StartAccount[],
  models: ModelOption[],
  efforts: { id: string; label: string }[],
  pick: AutoPick | null,
  agents: AgentOption[],
  first: Choice | null,
  picks: StartPicks,
  lastPlace: (choice: Choice) => StartPlace | undefined,
  groups: RoutingGroup[] = [],
): ChosenStart {
  const { agent, effort, place, resuming = false, sessionModel = null } = picks;
  const agentNow = agent && isAcceptedAgent(agent, agents, accounts, groups) ? agent : first ? agentId(first, null, groups) : null;
  const { choice, model: chosenModel } = agentNow ? parseAgent(agentNow) : { choice: null, model: null };
  const group = isGroup(choice, groups);
  const autoFor = isAuto(choice) || !!group;
  const activePick = isAuto(choice) ? pick : group ? pickFromGroup(group, accounts) : null;
  const account = activePick ? activePick.account : accountFor(choice, pick, groups, accounts);
  const accountInfo = accounts.find((a) => a.name === account);
  const harness = accountInfo?.harness ?? null;
  const autoModel = activePick?.model ?? null;
  const allPlaces = placesFor(choice, accounts, pick, groups);
  const tunedPlaces = allPlaces.filter((p) => placeTakesModel(p.place, resuming));
  const fallbackPlace = () => (choice ? (settledPlace(choice, accounts, pick, groups) ?? lastPlace(choice)) : undefined);
  const accountLevels = accountInfo?.efforts?.length ? accountInfo.efforts : efforts;
  const takesEffort = (accountInfo?.efforts?.length ?? 0) > 0;
  const explicitEffort = effort === OWN_EFFORT ? null : effort;
  const groupEffort = effort == null && autoFor ? (activePick?.effort ?? null) : null;
  // One a group's member names, not one fallen back to, which gives way to a place that takes none.
  const hasModel = !!chosenModel || (!!autoModel && !activePick?.spent);
  const candidateTuned = (hasModel || (!!(explicitEffort ?? groupEffort) && takesEffort)) && tunedPlaces.length > 0;
  const candidatePlace = pickPlace(candidateTuned ? tunedPlaces : allPlaces, place, fallbackPlace);
  const defaultModel = accountInfo?.defaultModel ?? null;
  // A Codealong resume with no explicit model continues on the session's own model (`start.rs`
  // `runs_on`), whereas a terminal resume uses the account's default.
  const implicitModel = resuming && candidatePlace === 'codealong' ? (sessionModel ?? defaultModel) : defaultModel;
  const effortModel = (autoFor ? autoModel : chosenModel) ?? implicitModel;
  // The levels its account takes (Codex's go past Claude Code's), narrowed to the chosen model's
  // own supported levels where the harness lists them (`ModelOption.efforts`).
  const levels = effortsForModel(accountLevels, ownModels(accountInfo, models), effortModel);
  // Explicit pick, else the routing group member's effort resolved to the nearest level this
  // model supports (matching `codex/models.rs::nearest_effort`, so the quick panel agrees with
  // `codealong start` rather than falling back to the account default).
  const wanted = explicitEffort ?? nearestEffort(accountLevels, levels, groupEffort);
  const wantedOffered = !!wanted && levels.some((e) => e.id === wanted);
  const tuned = (hasModel || (wantedOffered && takesEffort)) && tunedPlaces.length > 0;
  const places = tuned ? tunedPlaces : allPlaces;
  const placeNow = tuned === candidateTuned ? candidatePlace : pickPlace(places, place, fallbackPlace);
  // A harness whose command line takes a model; Codealong hands it to an adapter the same way.
  const placeTakes = picks.inApp || (!!placeNow && placeTakesModel(placeNow, resuming));
  const takesAModel = placeTakes && ((accountInfo?.models?.length ?? 0) > 0 || (!!chosenModel && !!accountInfo && offersModel(accountInfo, chosenModel)));
  const modelNow = takesAModel ? (autoFor ? autoModel : chosenModel) : null;
  const startsOn = takesAModel ? (modelNow ?? defaultModel) : null;
  // A Mac whose Codealong doesn't know effort yet lists no levels. An account that lists no
  // models still takes one (a Codex account Codex hasn't run in has no list yet).
  const effortTaken = placeTakes && takesEffort && modelFamily(startsOn) !== 'haiku' && wantedOffered;
  const effortNow = effortTaken ? wanted : null;
  return {
    agentNow,
    choice,
    chosenModel,
    autoFor,
    suggestedBy: picks.pickedBy,
    account,
    accountInfo,
    harness,
    places,
    placeNow,
    ...worktreeForStart(picks, accountInfo, places.find((p) => p.place === placeNow)),
    takesAModel,
    modelNow,
    defaultModel,
    ownModel: implicitModel,
    startsOn,
    effortModel,
    efforts: levels,
    effortShown: wantedOffered ? wanted : null,
    effortNow,
    effortWord: levels.find((e) => e.id === effortNow)?.label ?? null,
    modelShown: modelWords(takesAModel, placeNow, harness, modelNow, defaultModel, ownModels(accountInfo, models)),
  };
}

// What the quick panel's Start, its label while it starts and the agent menu say. Each is
// the words for one choice of account, model, effort and place, worked out from the choice.

/** What a session starts on, for Start's words and the label while it starts:
 *  " on Opus at high effort", " on GPT-6.3 Astra in persistent mode", or nothing for the account's own. */
export function onModelWords(startsOn: string | null, effortWord: string | null, models: ModelOption[]): string {
  const effort = !effortWord ? '' : effortWord.toLowerCase() === 'persistent' ? ' in persistent mode' : ` at ${effortWord.toLowerCase()} effort`;
  return `${startsOn ? ` on ${modelName(startsOn, models)}` : ''}${effort}`;
}

/** What the agent chip says of the model: the one a session starts on where Codealong hands the
 *  model over (`takesAModel`), else who picks it. Null when nothing need be said. */
export function modelWords(takesAModel: boolean, place: StartPlace | null, harness: Harness | null, model: string | null, defaultModel: string | null, models: ModelOption[]): string | null {
  if (!takesAModel) {
    if (place === 'claude-app') return 'model chosen in the Claude app';
    if (place === 'codex-app') return 'model chosen in Codex';
    if (harness === 'opencode') return 'OpenCode’s model';
    if (harness === 'codex') return 'Codex’s model';
    if (harness === 'antigravity') return 'Antigravity’s model';
    if (harness === 'cursor') return 'Cursor’s model';
    return null;
  }
  if (model) return modelName(model, models);
  return defaultModel ? modelName(defaultModel, models) : 'default model';
}

/** A start as Start's tooltip describes it. */
export interface StartPlan {
  /** The worktree it starts in, when there's one. */
  lane: Pick<Lane, 'repo' | 'callsign' | 'startsChats'> | null;
  account: string | null;
  /** Why the selected account has nowhere to start on this machine, or Auto or a group no account. */
  unavailable?: string | null;
  place: StartPlace | null;
  /** On another Mac: its name once your devices are read, and why it didn't say where its
   *  accounts can start, if it didn't. Null on this one. */
  mac: { name: string | null; error: string | null } | null;
  /** The board isn't read yet. */
  reading: boolean;
  /** Claude Code makes a new worktree for it. */
  newWorktree: boolean;
  /** `onModelWords`. */
  onModel: string;
  /** Something is typed, which goes as its prompt. */
  prompted: boolean;
  /** What the terminal place is called: Ghostty, iTerm2… */
  terminal: string;
  /** Background opens the terminal behind your windows: the account's harness has no background
   *  service of its own. */
  behind: boolean;
}

/** Start's line: what starting does, and where. */
export function startHappens(p: StartPlan): string {
  const mac = p.mac?.name ?? 'That machine';
  const there = startHappensThere(p, mac);
  return p.mac && p.lane && p.account && p.place ? `On ${mac}: ${there}` : there;
}

/** Where a start goes, as its words say it: the worktree, or a chat of its own (the repo chip
 *  says General chat). */
function startsIn(lane: Pick<Lane, 'callsign' | 'startsChats'>): string {
  return lane.startsChats ? 'a chat of its own' : lane.callsign;
}

/** Whether a start with nothing typed waits for its first prompt in a new session's panel in the
 *  main window (NewSession.tsx) rather than starting: in the background or in Codealong nothing of
 *  its own opens to write the prompt in, as a terminal or an app does, and a session started on
 *  no prompt only sat idle under its harness's own name for it (asked 2026-11-10). */
export function startsOnFirstSend(place: StartPlace | null, prompted: boolean): boolean {
  return !prompted && opensNothing(place);
}

function startHappensThere({ lane, account, unavailable, place, mac: on, reading, newWorktree, onModel, prompted, terminal, behind }: StartPlan, mac: string): string {
  if (!lane) return on ? `No worktrees in this project on ${mac}.` : reading ? 'Reading worktrees…' : 'No worktrees in this project yet.';
  if (!account || !place) return on?.error ? `${mac} didn’t say where its accounts can start: ${on.error}` : (unavailable ?? '');
  const does = startDoes({ lane, who: `${account}${onModel}`, onModel, place, newWorktree, prompted, terminal, behind });
  if (startsOnFirstSend(place, prompted)) return `${does.slice(0, -1)}, on the first prompt you send from the new session that opens for it.`;
  // What Start's tooltip has room to add after the words it shares with Jev's suggestions.
  const more =
    place === 'background' && !behind
      ? ' Attach a terminal any time.'
      : place === 'codealong'
        ? ' Its panel here shows the reply, takes the next prompt and answers what it asks.'
        : place === 'claude-app'
          ? ' You send it from there.'
          : place === 'codex-app' && !prompted
            ? ' You write the prompt there.'
            : '';
  return `${does}${more}`;
}

// A start's title, where and line are said the same by Start and Jev's start
// suggestions under the box, so the start ⌘⏎ makes reads against theirs at a glance.

/** A start's title: where it starts. */
export function startTitleWords(lane: Pick<Lane, 'repo' | 'callsign' | 'startsChats' | 'origin'>, newWorktree: boolean): string {
  if (lane.startsChats) return 'Start a general chat';
  return newWorktree ? `Start in a new worktree of ${lane.repo}` : `Start in ${lane.origin === 'main' ? `${lane.callsign} (main)` : lane.callsign}`;
}

/** The project and repo a start is in, at the right of its row. */
export function startWhereWords(lane: Pick<Lane, 'project' | 'repo' | 'startsChats'>): string {
  return lane.startsChats ? GENERAL_CHAT : `${lane.project} · ${lane.repo}`;
}

/** What a start does: "Starts claude on Opus in api in the background." `who` is the account
 *  with what it starts on (`onModelWords`), which is `onModel`; `newWorktree`, that its harness
 *  makes one for it. */
export function startDoes(s: { lane: Pick<Lane, 'repo' | 'callsign' | 'startsChats'>; who: string; onModel?: string; place: StartPlace | null; newWorktree: boolean; prompted: boolean; terminal: string; behind: boolean }): string {
  // The row's title says it's a general chat.
  const there = s.lane.startsChats ? 'a folder of its own' : s.lane.callsign;
  if (s.place === 'codealong') return `Codealong runs ${s.who} in ${there}.`;
  if (s.place === 'claude-app') return `The Claude app opens a new session in ${there}${s.prompted ? ' with this prompt filled in' : ''}.`;
  // Codealong makes the thread a prompt starts, on what's picked; without one the app picks.
  if (s.place === 'codex-app') return s.prompted ? `The Codex app starts a new thread${s.onModel ?? ''} in ${there} on this prompt.` : `Codex opens a new thread in ${there}.`;
  const how = s.place === 'terminal' ? ` in ${s.terminal}` : s.place === 'background' ? (s.behind ? ` in ${s.terminal}, behind your windows` : ' in the background') : '';
  return s.newWorktree && !s.lane.startsChats ? `Claude Code makes a new worktree of ${s.lane.repo} and starts ${s.who} there${how}.` : `Starts ${s.who} in ${there}${how}.`;
}

/** What the window that opened the panel says while a start is under way. `mac` is the other
 *  Mac's name, when it starts on one Codealong has heard from. */
export function startingLabel(place: StartPlace, account: string, onModel: string, lane: Pick<Lane, 'repo' | 'callsign' | 'startsChats'>, newWorktree: boolean, mac: string | null): string {
  const onMac = mac ? ` on ${mac}` : '';
  if (place === 'terminal' || place === 'background') return `Starting ${account}${onModel} in ${newWorktree ? `a new worktree of ${lane.repo}` : startsIn(lane)}${place === 'background' ? ' in the background' : ''}${onMac}…`;
  if (place === 'codealong') return `Starting ${account}${onModel} in Codealong${onMac}…`;
  if (place === 'claude-app') return `Opening a new session in the Claude app${onMac}…`;
  return `Opening a new thread in Codex${onMac}…`;
}

/** What the agent chip says: Auto, the routing group, or the account, and after it the account
 *  Auto or the group picked and the model, and then the effort, which goes first where there's no
 *  room. With no accounts, why: another Mac's may not have come yet. */
export function agentChipWords(c: { auto: boolean; group?: string | null; account: string | null; accounts: number; remote: { read: boolean; error: string | null } | null; model: string | null; effortWord: string | null }): { label: string; detail: string; effort: string } {
  const none = c.remote && !c.remote.read ? (c.remote.error ? 'Couldn’t read its accounts' : 'Reading accounts…') : 'No accounts';
  const label = c.accounts === 0 ? none : c.group ? c.group : c.auto ? 'Auto' : (c.account ?? 'No account');
  const detail = [c.auto || c.group ? c.account : null, c.model].filter(Boolean).join(' · ');
  return { label, detail, effort: c.effortWord ? effortPhrase(c.effortWord) : '' };
}

/** Why Auto starts the account and model it does (`AutoPick::reason`). */
export function autoWhy(p: AutoPick, now: number): string {
  const spent = p.spent ? `${p.spent.label}’s week is ${Math.round(p.spent.percent)}% used` : '';
  if (p.reason === 'pace') return spent || (p.resetsAt ? `paced · resets ${resetsPhrase(p.resetsAt, now)}` : 'paced');
  if (p.fallback) return 'preferred accounts are near their limits';
  if (spent) return spent;
  if (p.reason === 'reset' && p.resetsAt) return `week resets ${resetsPhrase(p.resetsAt, now)}`;
  return p.reason === 'room' ? 'most room' : '';
}

/** What an agent menu says of Auto, or of a routing group: what finds it by name, what finds it by
 *  what it would start (`also`), and the account and model that is, with why on hover. */
export interface RoutedWords {
  text: string;
  also: string;
  detail: string;
  why: string;
}

function routedWords(name: string, pick: AutoPick, accounts: StartAccount[], models: ModelOption[], why: string): RoutedWords {
  const a = accounts.find((x) => x.name === pick.account);
  const model = pick.model ?? a?.defaultModel ?? null;
  const said = model ? modelName(model, ownModels(a, models)) : null;
  return {
    text: name,
    also: [pick.account, a ? HARNESS_WORD[a.harness] : null, model, said].filter(Boolean).join(' '),
    detail: [pick.account, said].filter(Boolean).join(' · '),
    why,
  };
}

/** The agent menu's Auto line. */
export function autoOptionWords(pick: AutoPick, accounts: StartAccount[], models: ModelOption[], now: number): RoutedWords {
  return routedWords('auto', pick, accounts, models, autoWhy(pick, now));
}

/** A routing group's line in the agent menu. */
export function groupOptionWords(group: RoutingGroup, pick: AutoPick, accounts: StartAccount[], models: ModelOption[], now: number): RoutedWords {
  const why = group.strategy === 'alternate-harness' ? 'alternates harnesses' : group.strategy === 'round-robin' ? 'round robin' : autoWhy(pick, now) || (group.strategy === 'pace' ? 'paced' : '');
  return routedWords(group.name, pick, accounts, models, why);
}

/** An account's heading in the agent menu: its agent and plan, and what shows when its
 *  meters don't. */
export function accountHeadWords(a: StartAccount, u: Usage | undefined, note: string): { detail: string; note: string } {
  const cant = a.places.length === 0;
  return { detail: [HARNESS_WORD[a.harness], u?.plan].filter(Boolean).join(' · '), note: cant ? 'Can’t start from here' : note };
}

/** One of an account's lines in the agent menu: what its filter matches, and what it says. Its
 *  models go by its own names for them: two harnesses can list one id (Codex and Cursor each have
 *  `gpt-5.6-sol`) under names of their own. */
export function agentOptionWords(o: Pick<AgentOption, 'model'>, a: StartAccount, all: ModelOption[]): { text: string; label: string; detail: string | null } {
  const models = ownModels(a, all);
  const cant = a.places.length === 0;
  const text = [a.name, HARNESS_WORD[a.harness], ...(o.model ? [o.model, modelName(o.model, models)] : ['default', a.defaultModel && takesModel(a) ? modelName(a.defaultModel, models) : ''])].filter(Boolean).join(' ');
  if (o.model) return { text, label: modelName(o.model, models), detail: models.find((m) => m.id === o.model)?.label.split(': ')[1] ?? null };
  if (takesModel(a)) return { text, label: a.defaultModel ? modelName(a.defaultModel, models) : 'Default', detail: a.defaultModel ? 'Default' : `The one ${HARNESS_WORD[a.harness]} starts on` };
  const detail = cant ? (a.unavailable ?? null) : a.harness === 'codex' ? 'The model is chosen in Codex' : a.harness === 'opencode' ? 'The model comes from OpenCode’s settings' : null;
  return { text, label: a.name, detail };
}

/** What the effort row under the agent menu's models says beside the levels: who picks for a
 *  harness that picks its own (an account that lists no levels: `takesEffort`), that Haiku takes
 *  none, or null for the keys that step it. */
export function effortNote(harness: Harness | null, model: string | null, takesEffort = harness === 'claude'): string | null {
  if (harness && !takesEffort) return `${HARNESS_WORD[harness]} picks its own`;
  return modelFamily(model) === 'haiku' ? 'Haiku takes none' : null;
}

/** An effort level's display label among `efforts` (`xhigh` → `Extra`), else the id as written. */
export function effortLabel(efforts: readonly { id: string; label: string }[], id: string | null | undefined): string | null {
  const level = id?.trim();
  if (!level) return null;
  return efforts.find((e) => e.id === level)?.label ?? level;
}

/** What the effort row's Default option says: `Default (Extra)` when the resolved default is
 *  known, else `Default`. */
export function effortDefaultLabel(efforts: readonly { id: string; label: string }[], defaultEffort: string | null | undefined): string {
  const label = effortLabel(efforts, defaultEffort);
  return label ? `Default (${label})` : 'Default';
}

/** What the effort row's Default says it is: where the account's default level comes from. */
export function effortDefaultTitle(
  harness: Harness | null,
  defaultEffort?: string | null,
  defaultEffortFrom?: string | null,
  accountName?: string | null,
  efforts: readonly { id: string; label: string }[] = [],
): string {
  const label = effortLabel(efforts, defaultEffort);
  if (label && defaultEffortFrom === 'account') {
    return `${accountName ?? 'This account'}’s default effort in Codealong (${label})`;
  }
  if (label && defaultEffortFrom === 'harness') {
    return `${harness ? HARNESS_WORD[harness] : 'Harness'}’s default effort in Codealong (${label})`;
  }
  const native = harness === 'codex' ? 'config.toml’s model_reasoning_effort' : 'settings.json’s effortLevel';
  if (label && defaultEffortFrom === 'native') {
    return `The account’s own: ${native} (${label})`;
  }
  return `The account’s own: ${native}, else the model’s`;
}

/** Whether a start at `place` can create a new worktree (everything except the desktop apps, which
 *  have their own worktree UI). */
export function placeMakesWorktree(place: StartPlace): boolean {
  return place === 'terminal' || place === 'background' || place === 'codealong';
}

/** Who makes a new worktree for a start of `account`'s at `place`: the harness's own CLI flag
 *  (`claude --worktree`, Cursor `--worktree`), else Codealong itself (on Macs that support
 *  `codealongWorktree`, for any non-app place), else nobody. */
export function worktreeMaker(account: Pick<StartAccount, 'worktree' | 'codealongWorktree'> | undefined, place: StartPlace | null): 'harness' | 'codealong' | null {
  if (!account || !place) return null;
  if (onCommandLine(place) && account.worktree) return 'harness';
  return placeMakesWorktree(place) && account.codealongWorktree ? 'codealong' : null;
}

/** A local app works in the folder it receives. It cannot promise to leave a busy checkout
 *  or create a worktree. Keep New worktree pending until an existing folder is picked. */
function worktreeForStart(picks: StartPicks, account: StartAccount | undefined, place: StartAccount['places'][number] | undefined) {
  if (picks.inApp) return { makesWorktree: false, codealongMakesWorktree: false, inNewWorktree: picks.newWorktree, isolatesIn: [] };
  const maker = worktreeMaker(account, place?.place ?? null);
  return { makesWorktree: !!maker, codealongMakesWorktree: maker === 'codealong', inNewWorktree: !!maker && picks.newWorktree, isolatesIn: place?.isolatesIn ?? [] };
}

/** What the repo menu's New worktree says of itself, on hover. */
export function newWorktreeTitle(makesWorktree: boolean, place: StartPlace | null, harness: Harness | null, byCodealong = false): string {
  const who = harness ? HARNESS_WORD[harness] : 'It';
  if (makesWorktree) {
    return byCodealong ? 'Codealong makes the worktree in .codealong/worktrees, from the default branch.' : `${who} makes the worktree: its folder, branch and base.`;
  }
  return place && placeMakesWorktree(place) ? `${who} can’t start in a new worktree from here.` : 'The app has its own worktree choice; pick it there before you send.';
}

/** Why New worktree can't be made from here, said beside it. */
export function noWorktreeWhy(place: StartPlace | null, harness: Harness | null): string {
  return place && placeMakesWorktree(place) ? `${harness ? HARNESS_WORD[harness] : 'It'} can’t make one` : 'The app has its own choice';
}

/** The effort one step along from `effort` (null is the account's own), among `efforts`, kept
 *  within them: ← and → under a model menu. */
export function effortStep(efforts: { id: string }[], effort: string | null, delta: -1 | 1): string | null {
  const steps: (string | null)[] = [null, ...efforts.map((e) => e.id)];
  return steps[Math.min(steps.length - 1, Math.max(0, Math.max(0, steps.indexOf(effort)) + delta))];
}

// Going on with a session that isn't running (start.rs `resume`): a start for the session's own
// account, so the picks come to what they would for a start (`startChoice`), among the places
// its sessions go on in.

/** What a resume picks: a line of the agent menu for the session's account (its own model, or
 *  one of its models), the effort, the place, and the mode by its id there (`resumeMode`). */
export type ResumePicks = Pick<StartPicks, 'agent' | 'effort' | 'place'> & { mode?: string | null };

/** The account of a session on another of your machines, as a resume from here offers it: not in
 *  an app, which would open there with the prompt on that machine's clipboard. */
export function farAccount(a: StartAccount): StartAccount {
  return { ...a, resumes: a.resumes?.filter((p) => p !== 'claude-app' && p !== 'codex-app') };
}

/** The session's account as a resume offers it: only the places its sessions go on in, and no
 *  `start` setting, which says where new sessions start. */
export function resumeAccount(a: StartAccount): StartAccount {
  return { ...a, places: a.places.filter((p) => a.resumes?.includes(p.place)), chosen: null };
}

/**
 * What a resume's picks come to (`startChoice` for the session's account alone): where it can go
 * on, only where a model goes once one is picked, and the model and effort where the place takes
 * them. Without a place picked it goes on where its account's sessions last went on from here
 * (`last`), else in Codealong when offered, else in a terminal.
 */
export function resumeChoice(
  account: StartAccount,
  models: ModelOption[],
  picks: ResumePicks,
  last: StartPlace | undefined,
  sessionModel?: string | null,
): ChosenStart {
  const a = resumeAccount(account);
  const listed = a.models ?? models;
  const fallback: StartPlace = a.places.some((p) => p.place === 'codealong') ? 'codealong' : 'terminal';
  return startChoice([a], listed, a.efforts ?? [], null, agentOptions([a], listed, null), a.name, { ...picks, newWorktree: false, resuming: true, sessionModel }, () => last ?? fallback);
}

/** The picks with `place` picked, from the box's place chip or its agent menu's Runs in row: a
 *  model picked stays only where the place takes one. */
export function withResumePlace(picks: ResumePicks, place: StartPlace): ResumePicks {
  return { ...picks, place, agent: placeTakesModel(place, true) ? picks.agent : null };
}

/** What the engine is asked for, from what the picks came to, in `mode` where one was picked. */
export function resumeIn(c: Pick<ChosenStart, 'placeNow' | 'modelNow' | 'effortNow'>, mode: string | null = null): ResumeIn | null {
  return c.placeNow ? { place: c.placeNow, model: c.modelNow, effort: c.effortNow, ...(mode ? { mode } : {}) } : null;
}

/** The mode a session that last ran in `ran` goes on in when it's asked for none, as the engine
 *  says it (api.rs `ResumeModes::goes_on_in`): a record names a mode with no id where nothing
 *  switches it there, so it goes by the name. */
export function goesOnInMode(modes: ResumeModes, ran: SessionMode | undefined): SessionMode | undefined {
  const kept = ran && modes.offered.find((m) => m.label === ran.label && !!m.id && modes.kept.includes(m.id));
  return kept ?? modes.offered.find((m) => !!m.id && m.id === modes.otherwise);
}

/** The modes a session that isn't running can go on in where its picks have it go on, the one it
 *  goes on in (`now`: the one `picked` while that place offers it), and the one to ask for. Null
 *  where that place offers none, and for a bot's session that asks before it changes anything,
 *  which does so whatever mode it's in. */
export function resumeMode(
  c: Pick<ChosenStart, 'places' | 'placeNow'>,
  s: Pick<Session, 'mode' | 'bot'>,
  picked: string | null | undefined,
): { offered: SessionMode[]; now: SessionMode | undefined; asked: string | null } | null {
  const modes = c.places.find((p) => p.place === c.placeNow)?.modes;
  if (!modes || s.bot?.asksFirst) return null;
  const asked = picked ? modes.offered.find((m) => m.id === picked) : undefined;
  return { offered: modes.offered, now: asked ?? goesOnInMode(modes, s.mode), asked: asked?.id ?? null };
}

/** What sending to a session that isn't running does, after "it isn't running, so": its box's
 *  placeholder says it. `behind`: Background is a terminal behind your windows. */
export function resumeWords(place: StartPlace, terminal: string, behind = false): string {
  switch (place) {
    case 'background':
      return behind ? `this resumes it in ${terminal}, behind your windows` : 'this resumes it in the background';
    case 'claude-app':
      return 'the Claude app opens it with this on the clipboard';
    case 'codex-app':
      return 'this goes on in the Codex app';
    case 'codealong':
      return 'Codealong runs it from now on';
    default:
      return `this resumes it in ${terminal}`;
  }
}

const RESUMED_KEY = 'codealong.resumed';
const PLACES: StartPlace[] = ['terminal', 'background', 'claude-app', 'codex-app', 'codealong'];

/** The place each account's sessions last went on in, as JSON; what isn't a place is left out. */
const placeByAccount: Codec<Record<string, StartPlace>> = {
  parse: (raw) => {
    const v: unknown = JSON.parse(raw);
    if (typeof v !== 'object' || v === null) return undefined;
    return Object.fromEntries(Object.entries(v).filter((e): e is [string, StartPlace] => PLACES.includes(e[1] as StartPlace)));
  },
  format: (v) => JSON.stringify(v),
};

/** The name an account's resumes are kept by: another machine's may go by the same one. */
export function resumedAs(account: string, device: string | null): string {
  return device ? `@${device}:${account}` : account;
}

/** Where `account`'s sessions last went on from this Mac's windows. */
export function resumedIn(account: string): StartPlace | undefined {
  return readStored(RESUMED_KEY, placeByAccount, {} as Record<string, StartPlace>)[account];
}

/** Keeps where a session of `account` went on, for the next one. */
export function rememberResumed(account: string, place: StartPlace): void {
  writeStored(RESUMED_KEY, placeByAccount, { ...readStored(RESUMED_KEY, placeByAccount, {} as Record<string, StartPlace>), [account]: place });
}
