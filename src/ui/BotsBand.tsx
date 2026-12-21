// The band the bots lead Sessions with (SessionsView.tsx): a section heading of their own, its
// fold caret on the left as every heading's is, then each bot's face in your order (bots.ts
// `useBotOrder`) with its status at the corner (bots.ts `botBadge`), and a dashed + after them
// that makes one (BotDialog.tsx); at its right end, a link that shows the idle bots' rows under it
// or hides them again, as Pinned's shows its snoozed pins: only the active ones are listed until you
// ask for every one (bots.ts `BotsShown`). A face's
// click opens its bot as its row's would, listed or not; its right-click has its row's menu;
// resting on it shows a card of where it stands, what it last said and its helpers
// (HoverCard.tsx); dragged out of the window, it pins the bot to the desktop (DesktopBot.tsx).
// With no bot there's no band, and New bot is in the View bar.

import { botBadge, botPin, idleBots, type BotBadge, type BotsShown } from '../bots';
import { openBotDialog } from '../botDialog';
import { agoPhrase, duration } from '../format';
import { helperStands } from '../lanes';
import type { BotItem, Session } from '../types';
import { HoverCard, useHoverCard, type HoverCardState } from './HoverCard';
import { Chip, cx, Icon, Rich, Row, SessionEmblem, SessionGlyph, StatusGlyph } from './primitives';
import type { SessionItem } from './SessionsView';
import { useRowDrag, type DragProps } from './useRowDrag';

/** How many of a bot's helpers its card names. */
const CARD_HELPERS = 6;

interface BotsBandProps {
  /** Every bot's row (bots.ts `botRows`), listed under the band or not. */
  bots: readonly SessionItem[];
  /** Everything under a bot's session (its helpers, the ones at work its row leaves out too, and
   *  the sessions it started where those go under it), by its session's key. */
  under: (key: string) => readonly SessionItem[] | undefined;
  shown: BotsShown;
  onShown: (next: BotsShown) => void;
  folded: boolean;
  /** Folds the rows away and back; none while a search is on, which lists what it finds. */
  onToggle?: () => void;
  /** No row is listed under it, folded or not: it closes as a folded heading does. */
  empty: boolean;
  /** The row selected in the list, which a face's ring shows. */
  selectedKey: string | null;
  now: number;
  /** The bot a dragged session is currently hovering over to attach to. */
  dropBotId?: string | null;
  onSelect: (row: SessionItem) => void;
  onContextMenu: (row: SessionItem) => void;
}

export function BotsBand({ bots, under, shown, onShown, folded, onToggle, empty, selectedKey, now, dropBotId, onSelect, onContextMenu }: BotsBandProps) {
  const active = shown === 'active';
  const row = (key: string) => bots.find((r) => r.key === key);
  const drag = useRowDrag({ desktop: (key) => botPin(row(key)?.session.bot), label: (key) => nameOf(row(key)?.session) });
  return (
    <div className={cx('ca-bay', 'ca-bay--section', 'ca-botsband', (folded || empty) && 'is-folded')} role="heading" aria-level={3}>
      {onToggle ? (
        <button type="button" className="ca-bay-toggle ca-botsband-fold" aria-expanded={!folded} aria-label={folded ? 'Show the bots’ rows' : 'Hide the bots’ rows'} title={folded ? 'Show the bots’ rows' : 'Hide the bots’ rows'} onClick={onToggle}>
          <Icon name={folded ? 'chevron-right' : 'chevron-down'} size={12} className="ca-bay-chevron" />
        </button>
      ) : (
        <span className="ca-botsband-fold" aria-hidden="true" />
      )}
      <div className="ca-botsband-faces" role="toolbar" aria-label="Bots">
        {bots.map((r) => (
          <BotFaceButton key={r.key} row={r} helpers={under(r.session.key) ?? []} selected={r.key === selectedKey} drop={!!dropBotId && r.session.bot?.id === dropBotId} now={now} drag={drag.rowProps(r.key, null, 0)} onSelect={onSelect} onContextMenu={onContextMenu} />
        ))}
        <button type="button" className="ca-botsband-new" aria-label="New bot" title="New bot: an agent Codealong keeps going for you under a name of its own, one session at a time" onClick={() => openBotDialog('new')}>
          <Icon name="plus" size={16} />
        </button>
      </div>
      {/* Its caret has no toggle only while a search is on, which lists every bot (bots.ts
          `botsListedRows`): the link then only counts them, as Pinned's does its snoozed pins. */}
      {!folded && <IdleBotsToggle idle={idleBots(bots, under)} shown={!active} onToggle={onToggle && (() => onShown(active ? 'all' : 'active'))} />}
      {drag.ghost}
    </div>
  );
}

/** How many bots are idle, and a link to list their rows or hide them again, as Pinned's for its
 *  snoozed pins (PinnedSection.tsx); none with no idle bot. Its tooltip names each. With no
 *  `onToggle`, while a search lists every bot, it only counts them. */
function IdleBotsToggle({ idle, shown, onToggle }: { idle: readonly SessionItem[]; shown: boolean; onToggle?: () => void }) {
  if (idle.length === 0) return null;
  const one = idle.length === 1;
  const said = !onToggle ? 'listed while you search' : shown ? `listed until you hide ${one ? 'it' : 'them'}` : `out of sight until ${one ? 'it needs' : 'one needs'} you, it’s your turn, it listens or it works`;
  const title = `${idle.length} idle ${one ? 'bot' : 'bots'}, ${said}:\n${idle.map((r) => nameOf(r.session)).join('\n')}`;
  if (!onToggle)
    return (
      <span className="ca-bay-action ca-bay-hint ca-botsband-idle" title={title}>
        {idle.length} idle
      </span>
    );
  return (
    <span className="ca-bay-action ca-bay-hint">
      <button type="button" className="ca-linkbtn ca-botsband-idle" aria-expanded={shown} title={title} onClick={onToggle}>
        {shown ? 'Hide idle' : `Show ${idle.length} idle`}
      </button>
    </span>
  );
}

/** What a face says of its bot, to a reader and on its card. */
const BADGE_WORD: Record<BotBadge, string> = { needs: 'needs you', error: 'stopped with an error', unread: 'your turn', working: 'working', listening: 'listening', idle: 'idle', stopped: 'no session' };

/** A bot's name: its own, which its session's title may not be. */
const nameOf = (s: Session | undefined): string => s?.bot?.name ?? s?.title ?? '';

interface FaceProps {
  row: SessionItem;
  helpers: readonly SessionItem[];
  selected: boolean;
  drop: boolean;
  now: number;
  /** Dragging it out of the window pins the bot to the desktop. */
  drag: DragProps;
  onSelect: (row: SessionItem) => void;
  onContextMenu: (row: SessionItem) => void;
}

function BotFaceButton({ row, helpers, selected, drop, now, drag, onSelect, onContextMenu }: FaceProps) {
  const card = useHoverCard();
  const s = row.session;
  const badge = botBadge(s, helpers.map((h) => h.session));
  const name = row.lane.device ? `${nameOf(s)} · ${row.lane.device.name}` : nameOf(s);
  return (
    <>
      <button
        ref={(el) => void (card.anchor.current = el)}
        type="button"
        data-bot-drop={row.lane.device ? undefined : s.bot?.id}
        className={cx('ca-botsband-face', (badge === 'needs' || badge === 'unread') && `is-${badge}`, selected && 'is-selected', drop && 'is-drop', drag.extraClass)}
        aria-label={`${name}, ${BADGE_WORD[badge]}`}
        aria-pressed={selected}
        onClick={() => {
          card.close();
          onSelect(row);
        }}
        onContextMenu={(e) => {
          e.preventDefault();
          card.close();
          onContextMenu(row);
        }}
        onPointerDown={(e) => {
          card.close();
          drag.onPointerDown(e);
        }}
        onMouseEnter={card.show}
        onMouseLeave={card.hide}
      >
        {s.emblem ? <SessionEmblem emblem={s.emblem} of={s.key} size={26} /> : <Icon name="robot" size={18} />}
        <span className="ca-botsband-badge" aria-hidden="true">
          <StatusGlyph status={badge} size={10} title="" />
        </span>
      </button>
      {card.open && card.anchor.current && <BotCard card={card} name={name} session={s} helpers={helpers} badge={badge} now={now} />}
    </>
  );
}

/** Where a bot stands, as its card's first line says it: what its face says, since when, and which
 *  of its sessions it's on. */
export function botStands(s: Pick<Session, 'statusSince' | 'lastActivity' | 'bot'>, badge: BotBadge, now: number): string {
  const word = BADGE_WORD[badge].charAt(0).toUpperCase() + BADGE_WORD[badge].slice(1);
  const head = badge === 'working' ? `${word} for ${duration(s.statusSince ?? s.lastActivity, now)}` : word;
  const since = badge === 'working' || badge === 'listening' || badge === 'stopped' ? '' : `last active ${agoPhrase(s.lastActivity, now)}`;
  const session = s.bot?.current && s.bot.n > 0 ? `session ${s.bot.n}` : '';
  return [head, since, session].filter(Boolean).join(' · ');
}

function BotCard({ card, name, session: s, helpers, badge, now }: { card: HoverCardState; name: string; session: Session; helpers: readonly SessionItem[]; badge: BotBadge; now: number }) {
  const shown = helpers.slice(0, CARD_HELPERS);
  return (
    <HoverCard card={card} label={nameOf(s)} className="ca-botcard">
      <div className="ca-hovercard-head">
        {s.emblem && <SessionEmblem emblem={s.emblem} of={s.key} size={18} />}
        <span className="ca-botcard-name">{name}</span>
      </div>
      <p className="ca-hovercard-meta">{botStands(s, badge, now)}</p>
      {s.detail && (
        <p className="ca-botcard-says">
          <Rich text={s.detail} now={now} />
        </p>
      )}
      {shown.length > 0 && (
        <div className="ca-botcard-helpers" role="list" aria-label="Its helpers">
          {shown.map((h) => (
            <div key={h.key} role="listitem" className="ca-botcard-helper">
              <SessionGlyph s={h.session} size={10} />
              <span className="ca-botcard-helpername">{h.session.title}</span>
              <span className="ca-botcard-helperstands">{helperStands({ status: h.session.status, since: h.session.statusSince ?? h.session.lastActivity }, now)}</span>
            </div>
          ))}
          {helpers.length > shown.length && <p className="ca-hovercard-meta">And {helpers.length - shown.length} more.</p>}
        </div>
      )}
    </HoverCard>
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
