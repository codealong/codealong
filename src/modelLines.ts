// How an account's models are listed in an agent menu (StartControls.tsx `accountOptions`), a line
// each, so the one you want is easy to see:
//
// - What asking for no model comes to is the line of that model, where the account lists it: a
//   Default line beside the model it stands for would say one thing twice. That's its default, or
//   for a session that goes on in Codealong the model it ran on, each marked as what it is.
// - Models that differ only in the level their names end in (Antigravity's `gemini-4-neon-high`,
//   "Gemini Neon (High)", and its `-low`, `-xhigh`…) are one line, whose level is picked under the
//   lines as an effort is (`levelsOf`). Found by a level's name, each is a line of its own again
//   (`finer`, find.ts).

import { hasVersion } from './find';
import { HARNESS_WORD } from './harness';
import { agentOptionWords, modelName, nearestEffort, ownModels, takesModel, type ModelOption } from './start';
import type { StartAccount } from './types';

/** One of the levels a line's models come in, and the model that runs at it. */
export interface ModelLevel {
  id: string;
  /** As the harness writes it: XHigh. */
  label: string;
  model: string;
}

/** Models listed as one: a model, or those that differ only in their level. */
export interface ModelLine {
  name: string;
  models: ModelOption[];
  /** Lowest first; none for a model that has one name. */
  levels: ModelLevel[];
}

/** The levels a model's name ends in, lowest first. */
const LEVELS = ['minimal', 'low', 'medium', 'high', 'xhigh', 'max', 'ultra'].map((id) => ({ id }));

/** A model's name without its level, when both its id and its label end in the same one: an
 *  "Orchestrator (Neon)" or a `gpt-5.1-codex-max` says something else there. */
function leveled(m: ModelOption): (ModelLevel & { base: string; name: string }) | null {
  const id = /^(.+)-([a-z]+)$/.exec(m.id);
  const label = /^(.+) \(([^()]+)\)$/.exec(m.label);
  if (!id || !label || label[2].toLowerCase().replace(/[\s-]/g, '') !== id[2] || !LEVELS.some((l) => l.id === id[2])) return null;
  return { base: id[1], name: label[1], id: id[2], label: label[2], model: m.id };
}

/** `models` as lines, each where the first of its models was listed. */
export function modelLines(models: ModelOption[]): ModelLine[] {
  const lines: (ModelLine & { base: string | null })[] = [];
  for (const m of models) {
    const l = leveled(m);
    const line = l && lines.find((x) => x.base === l.base);
    if (line) {
      line.models.push(m);
      line.levels.push({ id: l.id, label: l.label, model: l.model });
    } else {
      lines.push({ base: l?.base ?? null, name: l?.name ?? modelName(m.id, models), models: [m], levels: l ? [{ id: l.id, label: l.label, model: l.model }] : [] });
    }
  }
  const order = (l: ModelLevel) => LEVELS.findIndex((x) => x.id === l.id);
  // A model listed at one level alone has none to pick: it's listed by its whole name.
  return lines.map(({ name, models: own, levels }) => (own.length > 1 ? { name, models: own, levels: levels.sort((a, b) => order(a) - order(b)) } : { name: modelName(own[0].id, models), models: own, levels: [] }));
}

/** The levels `model` comes in among `models`, as a menu's effort row picks them; none for a
 *  model that has one name. */
export function levelsOf(models: ModelOption[], model: string | null | undefined): ModelLevel[] {
  return modelLines(models).find((l) => l.levels.some((x) => x.model === model))?.levels ?? [];
}

/** The level one step along from `model`'s, kept within them: ← and → under a menu. */
export function levelStep(levels: ModelLevel[], model: string | null, delta: -1 | 1): string | null {
  const at = levels.findIndex((l) => l.model === model);
  return at < 0 ? null : levels[Math.min(levels.length - 1, Math.max(0, at + delta))].model;
}

/** One of an account's lines in an agent menu. */
export interface AccountLine {
  /** What keeps it the same line when the model picking it asks for changes (its level). */
  key: string;
  /** The model picking it asks for; null for none, the account's or the session's own. */
  model: string | null;
  /** What finds it, and what it says. */
  text: string;
  label: string;
  detail: string | null;
  title?: string;
  /** A version typed may be its own, which it doesn't say (find.ts). */
  unversioned?: boolean;
  /** Its models one by one, found by what the line leaves out: their levels. */
  finer?: { model: string; text: string; label: string }[];
}

/** What an account's lines have for asking for no model: `named`, the line of the model that comes
 *  to; `auto`, Auto's pick, a line of its own (AgentMenu.tsx `agentPickSections`); `none`, nothing,
 *  where only a model by its name can be asked for (a running session's switch). */
export type OwnLine = 'named' | 'auto' | 'none';

/**
 * An account's lines in an agent menu: its own model first (`own`), then its default, then its
 * other models as it lists them. `chosen` is the model picked with it (null for none, undefined
 * where another account is): the line it's on stands for it, and the others go to the level
 * nearest its. `comesTo` is the model asking for none comes to: its default, unless a session
 * goes on with the one it ran on (start.ts `ChosenStart.ownModel`), when picking the default has
 * to ask for it by its name.
 */
export function accountLines(a: StartAccount, all: ModelOption[], chosen: string | null | undefined, own: OwnLine = 'named', comesTo: string | null = a.defaultModel ?? null): AccountLine[] {
  const models = takesModel(a) ? ownModels(a, all) : [];
  const lines = modelLines(models);
  const start = a.defaultModel ?? null;
  const lineOf = (model: string | null) => (model ? lines.find((l) => l.models.some((m) => m.id === model)) : undefined);
  const home = own === 'named' ? lineOf(comesTo) : undefined;
  const standard = own === 'named' ? lineOf(start) : undefined;
  const at = chosen ?? comesTo;
  const level = levelsOf(models, at).find((l) => l.model === at)?.id ?? 'high';
  const said = (name: string, ids: string[]) => `${a.name} ${HARNESS_WORD[a.harness]} ${name} ${ids.join(' ')}`;
  const line = (l: ModelLine): AccountLine => {
    const picked = l.models.find((m) => m.id === chosen)?.id;
    const near = nearestEffort(LEVELS, l.levels, level);
    const isDefault = l === standard && (l !== home || comesTo === start);
    const words = agentOptionWords({ model: l.models[0].id }, a, models);
    const asks = l === home ? null : isDefault ? start : (l.levels.find((x) => x.id === near)?.model ?? l.models[0].id);
    return {
      key: `${a.name}|${l.models[0].id}`,
      model: picked ?? asks,
      text: said(l.name, l.levels.length > 0 ? [] : [l.models[0].id, isDefault ? 'default' : '']).trim(),
      label: l.name,
      detail: isDefault ? 'Default' : l === home ? ITS_OWN : words.detail,
      title: isDefault ? ownTitle(a) : undefined,
      // One that says what it does in place of a version (Opus Plan Mode) isn't any version.
      unversioned: !words.detail && !hasVersion(l.models.map((m) => `${l.name} ${m.id}`).join(' ')),
      finer: l.levels.length > 0 ? l.levels.map((x) => ({ model: x.model, text: said(l.name, [x.label, x.model]), label: `${l.name} (${x.label})` })) : undefined,
    };
  };
  const first = [...new Set([home, standard])].filter((l) => l !== undefined);
  const rest = [...first, ...lines.filter((l) => !first.includes(l))].map(line);
  if (home || own === 'none') return rest;
  // Asking for none has a line of its own where no model listed is what it comes to.
  const key = `${a.name}|`;
  if (own === 'named' && models.length > 0 && comesTo && comesTo !== start) {
    const name = modelName(comesTo, models);
    return [{ key, model: null, text: said(name, [comesTo]), label: name, detail: ITS_OWN }, ...rest];
  }
  return [{ key, model: null, ...agentOptionWords({ model: null }, a, models), title: models.length > 0 ? ownTitle(a) : undefined }, ...rest];
}

/** What a session's own model says of itself, where that isn't its account's default. */
const ITS_OWN = 'Its model';

/** Where an account's default model is set. */
function ownTitle(a: StartAccount): string {
  return a.harness === 'claude' ? 'The model its settings.json starts on' : `The one ${HARNESS_WORD[a.harness]} starts on`;
}
