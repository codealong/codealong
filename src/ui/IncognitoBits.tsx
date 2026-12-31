// An incognito session (the engine's incognito.rs): the chip on its row and its header, and the quick
// panel's toggle that starts one.

import type { DeviceView, Lane, Session } from '../types';
import type { useStartPicks } from '../useStartChoice';
import { Chip, cx, Icon } from './primitives';

/** What an incognito session is kept from, and what isn't promised: the engine's incognito.rs has
 *  the rule. */
const INCOGNITO_WORDS =
  'Incognito: kept apart from your other sessions. Their agents aren’t shown it, it isn’t shown them, and each is asked not to look for the other. Its helpers are in it too. Best effort: its conversation is kept on this machine as any other’s is.';

/** An incognito session's chip: it's kept apart from the others, but for its helpers, and what
 *  that takes in is in its tooltip. `brief` leaves the word to it, on a line of a list. */
export function IncognitoChip({ session: s, brief = false }: { session: Pick<Session, 'incognito'>; brief?: boolean }) {
  if (!s.incognito) return null;
  return (
    <Chip className={cx('ca-incognitochip', brief && 'is-brief')} title={INCOGNITO_WORDS}>
      <Icon name="spy" size={12} title="Incognito" />
      {!brief && 'Incognito'}
    </Chip>
  );
}

type Picks = Pick<ReturnType<typeof useStartPicks>, 'appName' | 'incognito' | 'setIncognito'>;

/** Why the start picked can't be incognito, where it's asked to be: Codealong keeps apart only the
 *  sessions it lists on this machine, not another machine's (`device`, or the worktree's a
 *  suggestion names) or one a local app keeps to itself. Said, rather than started as any other. */
export function cantBeIncognito({ appName, incognito }: Picks, device: DeviceView | null, lane?: Lane): string | null {
  if (!incognito || !(appName || device || lane?.device)) return null;
  return 'Codealong keeps a session apart only on this machine, and where it lists it. Start it here in Codealong, or turn Incognito off.';
}

/** The quick panel's toggle: none where the start can't be incognito, but for one turned on before
 *  that was picked, which stays to be turned off. */
export function incognitoFor(picks: Picks, device: DeviceView | null, listen: boolean): { on: boolean; onFlip: () => void } | null {
  const on = picks.incognito;
  if (listen || (!on && (picks.appName || device))) return null;
  return { on, onFlip: () => picks.setIncognito(!on) };
}

/** The toggle in the box's foot that keeps the session about to start apart from your others: its
 *  icon alone, as on it turns the whole box dark and Start says so. */
export function IncognitoToggle({ on, onFlip, refocus, size }: { on: boolean; onFlip: () => void; refocus: () => void; size: number }) {
  return (
    <div className="ca-quick-pick">
      <button
        type="button"
        className="ca-quick-tool ca-quick-incognito"
        aria-pressed={on}
        aria-label="Incognito"
        title={`${INCOGNITO_WORDS}\nClick to ${on ? 'start it as any other' : 'start it incognito'}`}
        onMouseDown={(e) => e.preventDefault()}
        onClick={() => {
          onFlip();
          refocus();
        }}
      >
        <Icon name="spy" size={size} />
      </button>
    </div>
  );
}
