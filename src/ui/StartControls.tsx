// The controls for where a session goes and on what, wherever one is started or goes on: the
// quick panel's start row, the box of a session that isn't running (SessionAgent.tsx), and the
// agent menu everywhere else (AgentMenu.tsx). The rules for what they offer are start.ts's; these
// only draw them.

import { useState, type MouseEvent } from 'react';
import { usageNote } from '../harness';
import { accountLines, type OwnLine } from '../modelLines';
import type { AgentOption, ModelOption, RoutedWords } from '../start';
import { accountHeadWords, agentId, autoOptionWords, defaultEffortForModel, effortDefaultLabel, effortDefaultTitle, effortLabel, effortNote, groupOptionWords, isAuto, parseAgent, pickFromGroup } from '../start';
import type { AutoPick, Harness, Meter, RoutingGroup, StartAccount, StartPlace, Usage } from '../types';
import type { PickerOption, PickerSection } from './Picker';
import { cx, Icon, Kbd } from './primitives';
import { UsageMeter } from './StatusBar';

export function placeIcon(place: StartPlace): string {
  return place === 'terminal' ? 'terminal' : place === 'background' ? 'stack' : 'app';
}

/** An account's lines in an agent menu (modelLines.ts `accountLines`), the one `chosen` (an agent
 *  menu's id) checked. `idOf` names what picking a line asks for, where that isn't the account on
 *  the model (a session's move), and `comesTo` the model asking for none comes to, where that
 *  isn't its default. */
export function accountOptions(a: StartAccount, models: ModelOption[], chosen: string | null, own: OwnLine = 'named', idOf = (model: string | null) => agentId(a.name, model), comesTo?: string | null): PickerOption[] {
  const on = chosen === null ? null : parseAgent(chosen);
  const cant = a.places.length === 0;
  const check = (id: string) => <span className="ca-picker-check">{id === chosen ? <Icon name="check" size={14} /> : null}</span>;
  return accountLines(a, models, on?.choice === a.name ? on.model : undefined, own, comesTo).map((l) => {
    const id = idOf(l.model);
    return {
      id,
      line: l.key,
      lead: check(id),
      text: l.text,
      unversioned: l.unversioned,
      label: l.label,
      detail: l.detail,
      disabled: cant,
      title: cant ? (a.unavailable ?? undefined) : l.title,
      finer: l.finer?.map((f) => ({ id: idOf(f.model), lead: check(idOf(f.model)), text: f.text, label: f.label, disabled: cant })),
    };
  });
}

/** What the deepest levels are, on hover: they can use a great many tokens. */
const LEVEL_TITLES: Record<string, string> = {
  max: 'Maximum reasoning depth. It can use a great many tokens; for the hardest tasks.',
  ultra: 'Maximum reasoning, with Codex handing parts of the task to agents of its own. It can use a great many tokens.',
  persistent: 'Works autonomously on long-running tasks, resting between checks. It can use a great many tokens.',
};

/** The effort row under a model menu's lines: a setting for whichever model is chosen, so it
 *  stays while you look through them, or (`running`) a running session's level, which a pick
 *  switches, the account's own not being one to switch to. The levels are steps along a line,
 *  lowest first, filled up to the one it's at, which is said after them: a row of their names
 *  runs to two lines where a harness has seven. Default fills it to where the account's own
 *  comes to. With none to pick it only says who picks. Null where no account takes effort;
 *  `takesEffort` is whether the chosen one does. */
export function EffortFoot({
  efforts,
  allEfforts,
  value,
  onPick,
  harness,
  model,
  defaultEffort,
  defaultEffortFrom,
  accountName,
  running = false,
  takesEffort = true,
  keys = true,
}: {
  efforts: { id: string; label: string }[];
  /** Full account effort list (lowest first), used to resolve an unsupported configured default
   *  to the nearest level `efforts` supports (matching `codex/models.rs::nearest_effort`). */
  allEfforts?: { id: string; label: string }[];
  value: string | null;
  onPick: (e: string | null) => void;
  harness: Harness | null;
  model: string | null;
  defaultEffort?: string | null;
  defaultEffortFrom?: string | null;
  accountName?: string | null;
  running?: boolean;
  takesEffort?: boolean;
  /** ← → step it; false where they step another row. */
  keys?: boolean;
}) {
  // The level under the pointer is said before it's picked.
  const [over, setOver] = useState<string | null>(null);
  if (efforts.length === 0) return null;
  const label = <span className="ca-picker-foot-label">Effort</span>;
  const none = effortNote(harness, model, takesEffort);
  if (none) {
    return (
      <>
        {label}
        <span className="ca-effort-said is-quiet">{none}</span>
      </>
    );
  }
  const effectiveDefault = defaultEffortForModel(allEfforts ?? efforts, efforts, defaultEffort, defaultEffortFrom);
  const at = efforts.findIndex((e) => e.id === (value ?? effectiveDefault));
  // The filter keeps the keyboard.
  const press = { type: 'button' as const, role: 'radio', onMouseDown: (e: MouseEvent) => e.preventDefault() };
  return (
    <>
      {label}
      <div className={cx('ca-effort', value === null && 'is-own')} role="radiogroup" aria-label="Effort" title={running ? 'For this session only' : undefined} onMouseLeave={() => setOver(null)}>
        {!running && (
          <button {...press} className="ca-effort-own" aria-checked={value === null} title={effortDefaultTitle(harness, effectiveDefault, effectiveDefault ? defaultEffortFrom : null, accountName, efforts)} onMouseEnter={() => setOver(null)} onClick={() => onPick(null)}>
            Default
            <span className="ca-effort-word">{effortDefaultLabel(efforts, effectiveDefault).slice('Default'.length)}</span>
          </button>
        )}
        <span className="ca-effort-steps">
          {efforts.map((e, i) => (
            <button key={e.id} {...press} className={cx('ca-effort-step', i <= at && 'is-in')} aria-checked={value === e.id} title={LEVEL_TITLES[e.id]} onMouseEnter={() => setOver(e.id)} onClick={() => onPick(e.id)}>
              <span className="ca-effort-word">{e.label}</span>
            </button>
          ))}
        </span>
        <span className={cx('ca-effort-said', over === null && value === null && 'is-quiet')} aria-hidden="true">
          {effortLabel(efforts, over ?? value ?? effectiveDefault)}
        </span>
      </div>
      {keys && !running && <Kbd keys={['←', '→']} />}
    </>
  );
}

/** An account's heading in an agent menu: its name, what it is, and its meters, or why there are
 *  none. */
export function AccountHead({ name, detail, meters, note, now }: { name: string; detail: string; meters: Meter[] | null; note: string; now: number }) {
  return (
    <span className="ca-quick-acct">
      <span className="ca-quick-acct-name">{name}</span>
      <span className="ca-quick-acct-detail">{detail}</span>
      <span className="ca-quick-acct-meters">{meters && meters.length > 0 ? meters.map((m) => <UsageMeter key={m.key} meter={m} now={now} />) : <span className="ca-pick-note">{note}</span>}</span>
    </span>
  );
}

/**
 * The agent menu, as the quick panel starts a session with it and AgentMenu.tsx offers it with
 * Auto (an automation's agent, who answers questions about a PR):
 * Auto and any routing groups first where they're offered, saying whom they would start now
 * (`autoTitle` says what Auto means there), then each account under its heading with its usage,
 * each with its models, `chosen` checked (`accountOptions`). A line says one thing beside its
 * name, on its line; why is on hover.
 */
export function agentMenuSections(agents: AgentOption[], accounts: StartAccount[], pick: AutoPick | null, usage: Usage[], models: ModelOption[], now: number, chosen: string | null, autoTitle: string, groups: RoutingGroup[] = [], own: OwnLine = 'named'): PickerSection[] {
  const out: PickerSection[] = [];
  const autoOptions: PickerOption[] = [];
  const lead = <Icon name="sparkles" size={14} />;
  /** Why it would start the one it says, with what the line is, on hover. */
  const routed = (said: RoutedWords, title: string) => ({ text: said.text, also: said.also, detail: said.detail, lead, title: said.why ? `Now ${said.detail}: ${said.why}\n\n${title}` : title });
  const auto = agents.find((o) => isAuto(o.choice));
  if (auto && pick) autoOptions.push({ id: auto.id, label: 'Auto', ...routed(autoOptionWords(pick, accounts, models, now), autoTitle) });
  // It goes by a group whose accounts can't start now, which a box says under it (start.ts `nobodyWhy`).
  else if (auto) autoOptions.push({ id: auto.id, label: 'Auto', text: 'auto', detail: 'No account in its group can start here', lead, title: autoTitle });
  for (const g of groups) {
    const title = `Routing group (${g.strategy})`;
    const opt = agents.find((o) => o.choice === g.name);
    const gp = pickFromGroup(g, accounts);
    autoOptions.push(opt && gp ? { id: opt.id, label: g.name, ...routed(groupOptionWords(g, gp, accounts, models, now), title) } : { id: g.name, text: `${g.name} routing group`, label: g.name, detail: 'No account in this group can start here', lead, disabled: true, title });
  }
  if (autoOptions.length > 0) out.push({ key: 'auto', options: autoOptions });
  // The accounts that can't start here come last, out of the way of those that can.
  for (const a of [...accounts.filter((x) => x.places.length > 0), ...accounts.filter((x) => x.places.length === 0)]) {
    if (!agents.some((o) => o.choice === a.name)) continue;
    const u = usage.find((x) => x.account === a.name);
    const cant = a.places.length === 0;
    const head = accountHeadWords(a, u, usageNote(u));
    out.push({
      key: a.name,
      head: <AccountHead name={a.name} detail={head.detail} meters={cant ? null : (u?.meters ?? [])} note={head.note} now={now} />,
      options: accountOptions(a, models, chosen, own),
    });
  }
  return out;
}
