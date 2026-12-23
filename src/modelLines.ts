// How an account's models are listed in an agent menu (StartControls.tsx `accountOptions`), a line
// each, so the one you want is easy to see:
//
// - The account's own model is one line with its default, marked Default, where it lists it: a
//   Default line beside the model it stands for would say one thing twice.
// - Models that differ only in the level their names end in (Antigravity's `gemini-4-neon-high`,
//   "Gemini Neon (High)", and its `-low`, `-xhigh`…) are one line, whose level is picked under the
//   lines as an effort is (`levelsOf`). Found by a level's name, each is a line of its own again
//   (`finer`, find.ts).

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
  /** The model picking it asks for; null for the account's own. */
  model: string | null;
  /** What finds it, and what it says. */
  text: string;
  label: string;
  detail: string | null;
  title?: string;
  /** Its models one by one, found by what the line leaves out: their levels. */
  finer?: { model: string; text: string; label: string }[];
}

/** What an account's lines say of its own model: `default`, its default, on that model's line;
 *  `auto`, Auto's pick, a line of its own (AgentMenu.tsx `agentPickSections`); `none`, nothing,
 *  where only a model by its name can be asked for (a running session's switch). */
export type OwnLine = 'default' | 'auto' | 'none';

/**
 * An account's lines in an agent menu: its own model first (`own`), then its other models as it
 * lists them. `chosen` is the model picked with it (null for its own, undefined where another
 * account is): the line it's on stands for it, and the others go to the level nearest its.
 */
export function accountLines(a: StartAccount, all: ModelOption[], chosen: string | null | undefined, own: OwnLine = 'default'): AccountLine[] {
  const models = takesModel(a) ? ownModels(a, all) : [];
  const lines = modelLines(models);
  const start = a.defaultModel ?? null;
  const level = levelsOf(models, chosen ?? start).find((l) => l.model === (chosen ?? start))?.id ?? 'high';
  const said = (name: string, ids: string[]) => `${a.name} ${HARNESS_WORD[a.harness]} ${name} ${ids.join(' ')}`;
  const line = (l: ModelLine, isDefault: boolean): AccountLine => {
    const picked = l.models.find((m) => m.id === chosen)?.id;
    const near = nearestEffort(LEVELS, l.levels, level);
    const words = agentOptionWords({ model: l.models[0].id }, a, models);
    return {
      model: picked ?? (isDefault ? null : (l.levels.find((x) => x.id === near)?.model ?? l.models[0].id)),
      text: said(l.name, l.levels.length > 0 ? [] : [l.models[0].id, isDefault ? 'default' : '']).trim(),
      label: l.name,
      detail: isDefault ? 'Default' : words.detail,
      title: isDefault ? ownTitle(a) : undefined,
      finer: l.levels.length > 0 ? l.levels.map((x) => ({ model: x.model, text: said(l.name, [x.label, x.model]), label: `${l.name} (${x.label})` })) : undefined,
    };
  };
  const home = own === 'default' ? lines.find((l) => start && l.models.some((m) => m.id === start)) : undefined;
  const rest = lines.filter((l) => l !== home).map((l) => line(l, false));
  if (home) return [line(home, true), ...rest];
  if (own === 'none') return rest;
  return [{ model: null, ...agentOptionWords({ model: null }, a, models), title: models.length > 0 ? ownTitle(a) : undefined }, ...rest];
}

/** Where an account's default model is set. */
function ownTitle(a: StartAccount): string {
  return a.harness === 'claude' ? 'The model its settings.json starts on' : `The one ${HARNESS_WORD[a.harness]} starts on`;
}
