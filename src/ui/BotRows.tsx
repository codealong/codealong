// The heading over the bots that lead Sessions (SessionsView.tsx): how many it lists and, at its right
// end, a link that lists the idle ones too or puts them away again, as Pinned's shows its snoozed
// pins: only the active ones are listed until you ask for every one (bots.ts `BotsShown`), but for
// the one the panel shows. Every bot is in the sidebar (SideBots.tsx). And an archived bot's row.

import { botName, idleBots, type BotsShown } from '../bots';
import { snoozedWords } from '../snooze';
import type { BotItem } from '../types';
import { Chip, cx, Icon, Row, SectionHeader, SessionEmblem } from './primitives';
import type { SessionItem } from './SessionsView';

interface BotsHeadingProps {
  /** Every bot's row (bots.ts `botRows`), listed or not. */
  bots: readonly SessionItem[];
  /** How many rows are listed under it, the orchestrators' that are no bot's among them. */
  count: number;
  /** Everything under a bot's session (its helpers, the ones at work its row leaves out too, and
   *  the sessions it started where those go under it), by its session's key. */
  under: (key: string) => readonly SessionItem[] | undefined;
  shown: BotsShown;
  onShown: (next: BotsShown) => void;
  folded: boolean;
  /** Folds the rows away and back; none while a search is on, which lists what it finds. */
  onToggle?: () => void;
  /** The row the panel shows, listed whether its bot is idle or not. */
  selectedKey: string | null;
  /** A session is held over it, to be made a bot. */
  drop: boolean;
  now?: number;
}

export function BotsHeading({ bots, count, under, shown, onShown, folded, onToggle, selectedKey, drop, now = Date.now() }: BotsHeadingProps) {
  const active = shown === 'active';
  const idle = idleBots(bots, under).filter((r) => !active || r.key !== selectedKey);
  // Its caret has no toggle only while a search is on, which lists every bot (bots.ts
  // `botsListedRows`): the link then only counts them, as Pinned's does its snoozed pins.
  const hint = !folded && idle.length > 0 && <IdleBotsToggle idle={idle} shown={!active} now={now} onToggle={onToggle && (() => onShown(active ? 'all' : 'active'))} />;
  // A session let go on it is made a bot (SessionsView.tsx `botDropAt`).
  return (
    <div data-new-bot-drop className={cx('ca-bots-head', drop && 'is-drop')}>
      <SectionHeader label="Bots" count={count} hint={hint || undefined} folded={folded} onToggle={onToggle} />
    </div>
  );
}

/** How many bots are idle or snoozed, and a link to list their rows or hide them again, as
 *  Pinned's for its snoozed pins (PinnedSection.tsx); none with no idle or snoozed bot. Its
 *  tooltip names each. With no `onToggle`, while a search lists every bot, it only counts them. */
function IdleBotsToggle({ idle, shown, now, onToggle }: { idle: readonly SessionItem[]; shown: boolean; now: number; onToggle?: () => void }) {
  const snoozed = idle.filter((r) => r.session.snoozedUntil != null).length;
  const plain = idle.length - snoozed;
  const one = idle.length === 1;
  const onlySnoozed = snoozed > 0 && plain === 0;
  const said = !onToggle
    ? 'listed while you search'
    : shown
      ? `listed until you hide ${one ? 'it' : 'them'}`
      : onlySnoozed
        ? `out of sight until ${one ? 'it’s' : 'each is'} back`
        : `out of sight until ${one ? 'it needs' : 'one needs'} you, it’s your turn, it listens or it works`;
  const who = onlySnoozed
    ? `${snoozed} snoozed ${one ? 'bot' : 'bots'}`
    : snoozed > 0
      ? `${plain} idle and ${snoozed} snoozed bots`
      : `${idle.length} idle ${one ? 'bot' : 'bots'}`;
  const lines = idle.map((r) => (r.session.snoozedUntil != null ? `${botName(r.session)}, until ${snoozedWords(r.session, now)}` : botName(r.session))).join('\n');
  const title = `${who}, ${said}:\n${lines}`;
  const countLabel = onlySnoozed ? `${snoozed} snoozed` : snoozed > 0 ? `${plain} idle, ${snoozed} snoozed` : `${idle.length} idle`;
  const hideLabel = onlySnoozed ? 'Hide snoozed' : snoozed > 0 ? 'Hide idle & snoozed' : 'Hide idle';
  if (!onToggle)
    return (
      <span className="ca-bots-idle" title={title}>
        {countLabel}
      </span>
    );
  return (
    <button type="button" className="ca-linkbtn ca-bots-idle" aria-expanded={shown} title={title} onClick={onToggle}>
      {shown ? hideLabel : `Show ${countLabel}`}
    </button>
  );
}

/** Only the conversation header offers Restore. The row is never a drag target. */
export function ArchivedBotRow({ id, bot, selected, onSelect, onMenu }: { id: string; bot: BotItem; selected: boolean; onSelect: () => void; onMenu: () => void }) {
  return (
    <Row id={id} className="ca-lane is-item is-agent is-slim ca-archived-bot" selected={selected} onSelect={onSelect} onMenu={onMenu}>
      <div className="ca-seg ca-seg-glyph"><Icon name="archive" size={14} /></div>
      <div className="ca-seg ca-seg-main">
        <div className="ca-agentrow-line1">
          <SessionEmblem emblem={bot.face} of={bot.id} size={16} />
          <span className="ca-agentline-title">{bot.name}</span>
          <span className="ca-agentline-detail">{bot.status?.line || bot.project}</span>
          <span className="ca-chips ca-lane-tags"><Chip>Archived</Chip></span>
        </div>
      </div>
    </Row>
  );
}
