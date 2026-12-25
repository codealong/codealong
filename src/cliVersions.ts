// Whether each account's command line (`claude`, `codex`…) is the newest there is, as the engine
// reads it (cliversion.rs): which accounts the usage bar marks, and the words its tooltips and
// cards use.
import { HARNESS_WORD } from './harness';
import type { CliVersion, Harness, Usage } from './types';

/** An account's reading, when it's been read. */
export function cliVersionOf(list: CliVersion[] | undefined, account: string): CliVersion | undefined {
  return list?.find((v) => v.account === account);
}

/** A reading the usage bar marks: there's a newer one, and Codealong knows what brings it here. */
export type Behind = CliVersion & { installed: string; latest: string; update: string };

export function behind(v: CliVersion | undefined): v is Behind {
  return !!v?.outdated && !!v.installed && !!v.latest && !!v.update;
}

/** The version an account runs, for its chip's tooltip and card: `Codex 0.180.0, up to date`. Only
 *  the version where the newest there is isn't known, and nothing where neither is. */
export function versionWords(harness: Harness, v: CliVersion | undefined): string | null {
  if (!v?.installed) return null;
  const here = `${HARNESS_WORD[harness]} ${v.installed}`;
  if (behind(v)) return `${here}, ${v.latest} is out`;
  return v.latest && !v.outdated ? `${here}, up to date` : here;
}

/** Its heading in the chip's card. */
export function updateTitle(harness: Harness, v: Behind): string {
  return `${HARNESS_WORD[harness]} ${v.latest} is out`;
}

/** The other accounts the same update brings up to date: they run the same program. */
export function alsoUpdated(account: string, usage: Usage[], list: CliVersion[] | undefined): string[] {
  const own = cliVersionOf(list, account);
  const harness = usage.find((u) => u.account === account)?.harness;
  if (!own) return [];
  return usage.filter((u) => u.account !== account && u.harness === harness).map((u) => cliVersionOf(list, u.account)).filter((v): v is CliVersion => !!v?.outdated && v.installed === own.installed && v.update === own.update).map((v) => v.account);
}

/** Names in a sentence: `claude2`, `claude2 and claude-work`, `claude2, claude-work and cw`. */
function listed(names: string[]): string {
  return names.length < 2 ? names.join('') : `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`;
}

/** What the card says of it: what's here, who else the update covers, and what it leaves alone. */
export function updateText(v: Behind, others: string[]): string {
  const too = others.length ? ` The update covers ${listed(others)} too.` : '';
  return `You have ${v.installed}.${too} Sessions already running stay on it until they’re resumed.`;
}
