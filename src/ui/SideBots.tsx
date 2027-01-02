// The bots in the sidebar, whichever view shows: every bot of the project (every one's, under All
// projects) in your order (bots.ts `useBotOrder`), idle ones too, each with its face, its name and
// where it stands (bots.ts `botBadge`), and New bot after them (BotDialog.tsx). On the sidebar
// folded to its rail, their faces with that at the corner, and a +. A click shows a bot in
// Sessions, its conversation in the panel; a right-click has its row's menu; resting on one shows a
// card of where it stands, what it last said and its helpers (HoverCard.tsx); dragged among the
// others it moves there, and out of the window it's pinned to the desktop (DesktopBot.tsx). A session
// dragged onto one goes under it, and onto New bot or the heading is made a bot (SessionsView.tsx
// `botDropAt`). One your team shares says so, and those of the team's you have no copy of come after
// yours, greyed, each to add (not on the rail, whose + leads to them).

import { botBadge, botName, botPin, type BotBadge } from '../bots';
import { isBotPage, isBotThere, NEW_BOT_DROP, openBotDialog, openTeamBot, useBotDialog, useBotDropOver } from '../botDialog';
import { deviceLabel } from '../devices';
import { agoPhrase, duration } from '../format';
import { helperStands } from '../lanes';
import { snoozedWords } from '../snooze';
import { sharedWords, standing, teamBotOf, toAdd, useTeamBots } from '../teamBots';
import type { BotItem, Session, TeamBot } from '../types';
import { HoverCard, useHoverCard, type HoverCardState } from './HoverCard';
import { cx, Icon, Rich, SessionEmblem, SessionGlyph, StatusGlyph } from './primitives';
import type { SessionItem } from './SessionsView';
import { useRowDrag, type DragProps } from './useRowDrag';

/** How many of a bot's helpers its card names. */
const CARD_HELPERS = 6;

export interface SideBotsProps {
  /** Every bot's row (bots.ts `botFaces`), listed in Sessions or not. */
  rows: readonly SessionItem[];
  /** Everything under each bot's session, by its key: its badge and its card go by it too. */
  under: ReadonlyMap<string, readonly SessionItem[]>;
  /** The row Sessions shows in its panel, while it's the view. */
  selectedKey: string | null;
  now: number;
  onSelect: (row: SessionItem) => void;
  onMenu: (row: SessionItem) => void;
  /** Moves one, by its session's key, to insertion point `index` among them. */
  onPlace: (key: string, index: number) => void;
  /** The project shown, whose team's bots there are to add. */
  project: string;
  bots: readonly BotItem[];
}

/** The bots, on the open sidebar or as faces on its rail. */
export function SideBots({ rows, under, selectedKey, now, onSelect, onMenu, onPlace, project, bots, rail = false }: SideBotsProps & { rail?: boolean }) {
  const row = (key: string) => rows.find((r) => r.session.key === key);
  const drag = useRowDrag({ onPlace, desktop: (key) => botPin(row(key)?.session.bot), label: (key) => botName(row(key)?.session) });
  const over = useBotDropOver();
  // Its settings' page stands for the bot in place of the row Sessions has selected.
  const on = useBotDialog();
  const adding = isBotPage(on) && on !== 'new' && 'adding' in on ? on.adding.id : null;
  const page = isBotPage(on) ? (isBotThere(on) ? on.id : (adding ?? 'new')) : null;
  const team = useTeamBots();
  const sharedOf = (r: SessionItem) => {
    const bot = bots.find((b) => b.id === r.session.bot?.id);
    const of = teamBotOf(team, bot);
    return bot && of ? { of, changed: standing(of, bot) === 'new' } : undefined;
  };
  return (
    <>
      {rail ? <span className="ca-rail-sep" aria-hidden="true" /> : <div className={cx('ca-label ca-side-label ca-sidebots-label', over === NEW_BOT_DROP && 'is-drop')} data-new-bot-drop>Bots</div>}
      <div className={cx('ca-sidebots', rail && 'is-rail')} {...drag.listProps}>
        {rows.map((r, i) => (
          <SideBot
            key={r.key}
            row={r}
            rail={rail}
            helpers={under.get(r.session.key) ?? []}
            shared={sharedOf(r)}
            active={page ? r.session.bot?.id === page : r.key === selectedKey}
            drop={!!over && r.session.bot?.id === over}
            now={now}
            drag={drag.rowProps(r.session.key, i, rows.length)}
            onSelect={onSelect}
            onMenu={onMenu}
          />
        ))}
        {!rail && toAdd(team, project).map((b) => (
          <button key={b.id} type="button" className={cx('ca-nav ca-sidebot is-add', adding === b.id && 'is-active')} aria-label={`${b.name}, add your copy`} title={sharedWords(b)} onClick={() => openTeamBot(b)}>
            <span className="ca-sidebot-face" aria-hidden="true">{b.emoji ? <SessionEmblem emblem={{ emoji: b.emoji, name: b.name }} of={b.id} size={16} /> : <Icon name="robot" size={14} />}</span>
            <span className="ca-nav-label">{b.name}</span>
            <Icon name="users" size={12} />
            <span className="ca-sidebot-addword">Add</span>
          </button>
        ))}
      </div>
      <button type="button" className={cx(rail ? 'ca-rail-btn' : 'ca-nav ca-side-newbot', page === 'new' && (rail ? 'is-on' : 'is-active'), 'ca-sidebots-new', over === NEW_BOT_DROP && 'is-drop')} data-new-bot-drop aria-label="New bot" title={NEW_BOT} onClick={() => openBotDialog('new')}>
        <Icon name="plus" size={rail ? 16 : 14} />
        {!rail && <span className="ca-nav-label">New bot</span>}
      </button>
      {drag.ghost}
    </>
  );
}

const NEW_BOT = 'New bot: an agent Codealong keeps going for you under a name of its own, one session at a time';

/** What's said of where a bot stands, to a reader and on its card. */
const BADGE_WORD: Record<BotBadge, string> = { needs: 'needs you', error: 'stopped with an error', unread: 'your turn', working: 'working', listening: 'listening', idle: 'idle', stopped: 'no session' };

interface SideBotProps {
  row: SessionItem;
  rail: boolean;
  helpers: readonly SessionItem[];
  /** The bot as its team shares it, and whether a change to it waits for you. */
  shared?: { of: TeamBot; changed: boolean };
  active: boolean;
  /** A session is held over it, to go under it. */
  drop: boolean;
  now: number;
  drag: DragProps;
  onSelect: (row: SessionItem) => void;
  onMenu: (row: SessionItem) => void;
}

function SideBot({ row, rail, helpers, shared, active, drop, now, drag, onSelect, onMenu }: SideBotProps) {
  const card = useHoverCard();
  const s = row.session;
  const badge = botBadge(s, helpers.map((h) => h.session));
  const name = botName(s);
  // One that lives on another of your machines: a mark on its face, named to a reader and on its card.
  const device = row.lane.device;
  const machine = device && deviceLabel(device.name);
  // An idle one, or one with no session, has no mark but that it's paused: only what's going on is said.
  const quiet = badge === 'idle' || badge === 'stopped';
  const waits = badge === 'needs' || badge === 'unread';
  const badgeWord = s.snoozedUntil != null && badge === 'idle' ? 'snoozed' : BADGE_WORD[badge];
  const paused = !!s.bot?.paused;
  return (
    <>
      <button
        ref={(el) => void (card.anchor.current = el)}
        type="button"
        data-bot-drop={row.lane.device ? undefined : s.bot?.id}
        data-drag-of={drag.dragOf}
        data-pin-index={drag.pinIndex}
        className={cx('ca-sidebot', rail ? 'ca-rail-btn' : 'ca-nav', active && (rail ? 'is-on' : 'is-active'), waits && 'is-waiting', drop && 'is-drop', drag.extraClass)}
        aria-label={`${name}, ${machine ? `on ${machine}, ` : ''}${shared ? 'shared with the team, ' : ''}${shared?.changed ? 'its shared instructions changed, ' : ''}${paused ? 'paused, ' : ''}${badgeWord}`}
        aria-pressed={active}
        onClick={() => {
          card.close();
          onSelect(row);
        }}
        onContextMenu={(e) => {
          e.preventDefault();
          card.close();
          onMenu(row);
        }}
        onPointerDown={(e) => {
          card.close();
          drag.onPointerDown(e);
        }}
        onMouseEnter={card.show}
        onMouseLeave={card.hide}
      >
        <span className="ca-sidebot-face">
          {s.emblem ? <SessionEmblem emblem={s.emblem} of={s.key} size={rail ? 20 : 16} /> : <Icon name="robot" size={rail ? 18 : 14} />}
          {device && (
            <span className={cx('ca-sidebot-device', !device.online && 'is-away')} aria-hidden="true">
              <Icon name="device-desktop" size={rail ? 9 : 8} />
            </span>
          )}
        </span>
        {!rail && <span className="ca-nav-label">{name}</span>}
        {!rail && shared && (
          <span className={cx('ca-sidebot-shared', shared.changed && 'is-changed')} aria-hidden="true">
            <Icon name="users" size={12} />
          </span>
        )}
        {!quiet && (
          <span className="ca-sidebot-badge" aria-hidden="true">
            <StatusGlyph status={badge} size={rail ? 9 : 10} title="" />
          </span>
        )}
        {quiet && paused && (
          <span className="ca-sidebot-badge" aria-hidden="true">
            <Icon name="player-pause" size={rail ? 9 : 12} />
          </span>
        )}
      </button>
      {card.open && card.anchor.current && <BotCard card={card} name={name} machine={machine} shared={shared} session={s} helpers={helpers} badge={badge} now={now} />}
    </>
  );
}

/** Where a bot stands, as its card's first line says it: what its face says, since when, and which
 *  of its sessions it's on. */
export function botStands(s: Pick<Session, 'statusSince' | 'lastActivity' | 'bot'> & Partial<Pick<Session, 'snoozedUntil' | 'snoozedForRoom' | 'snoozedWake'>>, badge: BotBadge, now: number): string {
  const snoozed = s.snoozedUntil != null ? snoozedWords(s, now) : null;
  const word = BADGE_WORD[badge].charAt(0).toUpperCase() + BADGE_WORD[badge].slice(1);
  const head = snoozed && badge === 'idle' ? `Snoozed until ${snoozed}` : badge === 'working' ? `${word} for ${duration(s.statusSince ?? s.lastActivity, now)}` : word;
  const until = snoozed && badge !== 'idle' ? `snoozed until ${snoozed}` : '';
  const since = snoozed || badge === 'working' || badge === 'listening' || badge === 'stopped' ? '' : `last active ${agoPhrase(s.lastActivity, now)}`;
  const session = s.bot?.current && s.bot.n > 0 ? `session ${s.bot.n}` : '';
  return [s.bot?.paused && 'Paused', head, until, since, session].filter(Boolean).join(' · ');
}

function BotCard({ card, name, machine, shared, session: s, helpers, badge, now }: { card: HoverCardState; name: string; machine?: string; shared?: { of: TeamBot; changed: boolean }; session: Session; helpers: readonly SessionItem[]; badge: BotBadge; now: number }) {
  const shown = helpers.slice(0, CARD_HELPERS);
  return (
    <HoverCard card={card} label={botName(s)} className="ca-botcard" beside>
      <div className="ca-hovercard-head">
        {s.emblem && <SessionEmblem emblem={s.emblem} of={s.key} size={18} />}
        <span className="ca-botcard-name">{name}</span>
      </div>
      <p className="ca-hovercard-meta">{machine ? `On ${machine} · ` : ''}{botStands(s, badge, now)}{shared && ' · shared with the team'}</p>
      {shared?.changed && <p className="ca-botcard-says">{shared.of.changedBy.name} changed its shared instructions. Your copy keeps the old ones until you accept them in its settings.</p>}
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
