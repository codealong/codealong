// The quick panel's list as it's drawn: a row of each kind, one line each (what it is, then why
// it's there, which gives way first), the heading each group of rows is under, and the notes under a
// group. Quick.tsx has the panel, what it lists and what a row does;
// quickRows.ts the rows that are the panel's own.

import type { RefObject } from 'react';
import { ago, agoPhrase } from '../format';
import { dueWords } from '../due';
import { scopeWords } from '../orchestrators';
import { keysIn } from '../platform';
import { prPills } from '../prStatus';
import { statusTime, type RowGroup, type TodoRow } from '../quick';
import { queueWants } from '../queueView';
import { botRowWhy, botRunsOn, standsIn, type BotRow } from '../quickBots';
import type { Row, RowSection, SendToRow, SuggestRow } from '../quickRows';
import { FOUND_UNDER, groupWord, typeOf, typeWord, type BoardRow, type DashboardRow, type QuickType, type ScheduleRow } from '../quickTypes';
import { sureness, toSessionSuggestion, type Suggestion, type suggestionWords } from '../route';
import { runsIn } from '../rowEnds';
import { nextWords, scheduleMark, scheduleRowLabel } from '../schedules';
import { skillWhere, type SkillRow } from '../skills';
import { todoAgent } from '../todos';
import type { Board, Lane, PrItem, Route } from '../types';
import { DeviceBadge } from './DeviceBadge';
import { SnoozeChip } from './LaneRow';
import { AheadChips } from './RaisedChips';
import { CheckBox, Chip, cx, Icon, Kbd, Marked, SaidText, STATUS_WORD, SessionEmblem, SessionGlyph } from './primitives';
import { ProjectPrefix } from './ProjectSaid';
import { PrGlyph } from './PrsView';
import { TodoGlyph } from './TodoBits';
import { descriptionLine } from './DescriptionEditor';
import type { DragProps } from './useRowDrag';

/** A suggestion's row in words: what ⏎ does, why, and where (route.ts `suggestionWords`, as the
 *  panel's choice of agent and place has it). */
type Describe = (sg: Suggestion) => ReturnType<typeof suggestionWords>;

/** What every row of the list is drawn from and does, the same for all of them. */
export interface RowsShown {
  /** The row selected, by its key. */
  active: string;
  /** The rows ⌘1 to ⌘9 reach, in order; null where neither those nor ⌘F are the list's (New
   *  session's, in a window that has other uses for them), so no row says a key but ⏎. */
  numbered: Row[] | null;
  now: number;
  /** The open questions on the same queue rows as the main window. */
  bots?: Board['bots'];
  /** Jev's answer for what's typed, and the one before it, which stands while the next is worked out. */
  route: Route | null;
  lastRoute: Route | null;
  /** Send to's rows keep a column for how likely Jev thinks each is. */
  sendLikely: boolean;
  describe: Describe;
  /** Whether the waiting window lists a worktree's sessions, for ⇥ to answer one there. */
  inWaiting: (lane: Lane) => boolean;
  /** A row's drag out of the panel (useRowDrag.tsx `rowProps`). */
  held: (key: string) => DragProps;
  /** A click on a row, and a right-click. */
  click: (key: string, e: React.MouseEvent) => void;
  menu: (r: Row) => void;
}

/** What a found todo's row says under its title: when it's due, then what it waits for, else the
 *  start of its description, else how many sessions it has. */
function todoWhy(r: TodoRow, now: number): string {
  const t = r.item.todo;
  const due = t.due && t.status !== 'done' ? dueWords(t.due, now)?.text : undefined;
  return [due, todoState(r)].filter(Boolean).join(' · ');
}

function todoState(r: TodoRow): string {
  const t = r.item.todo;
  if (t.waiting) return t.waiting.note ? `Waiting for ${t.waiting.note}` : 'Waiting';
  const live = r.item.sessions.find((x) => x.session.live);
  if (live) return `${live.session.account} · ${STATUS_WORD[live.session.status]}`;
  const n = r.item.sessions.length;
  return descriptionLine(t.description, 120) || (n > 0 ? `${n} session${n === 1 ? '' : 's'}` : 'No session yet');
}

/** What a PR's row says under its title, here and in Queue: its number, who opened it, and where it stands.
 *  Checks read as words ("10 checks passed"): the row has no icons to carry them. */
export function prWhy(pr: PrItem): string {
  return [`#${pr.number}`, pr.mine ? 'yours' : pr.author, ...prPills(pr).map((p) => (p.key === 'checks' ? p.title : p.text))].filter(Boolean).join(' · ');
}

/** Where a row's session, todo or PR is: its worktree or repo, after its project where the panel
 *  lists every project, the project shortening first; `lead` before them (a session's account). */
function RowPlace({ lead, project, place }: { lead?: string; project: string; place: string }) {
  return (
    <span className="ca-quick-row-where is-place">
      {lead && <span>{lead} ·</span>}
      <ProjectPrefix project={project} beside={[place]} />
      <span className="ca-quick-row-place">{place}</span>
    </span>
  );
}

/** A suggestion's row in words. Who a prompt could go to is under Or send it to, so a session or bot
 *  is just named, with how it stands; what sending does is in the row's tooltip. */
function faceWords(sg: Suggestion, said: ReturnType<Describe>): { title: string; why: string; where: string } {
  if (sg.kind === 'bot') return { title: sg.bot.name, why: said.why, where: botRunsOn(sg.bot, sg.session?.session ?? null) };
  if (sg.kind === 'send') return { title: sg.session.title, why: `${said.where} · ${sg.session.live ? STATUS_WORD[sg.session.status].toLowerCase() : 'not running'}`, where: '' };
  return said;
}

/** What a suggestion's row shows, but its keys. A session or bot on another machine says which, as
 *  a found one does. */
function SuggestionFace({ sg, describe, now }: { sg: Suggestion; describe: Describe; now: number }) {
  const { icon } = describe(sg);
  const said = faceWords(sg, describe(sg));
  const there = sg.kind === 'bot' ? sg.device : (sg.kind === 'send' || sg.kind === 'open') && sg.lane.device;
  const botFace = sg.kind === 'bot' && (sg.bot.face?.picture || sg.bot.face?.emoji) ? { emblem: sg.bot.face, of: sg.session?.session.key ?? sg.bot.id } : null;
  return (
    <>
      {botFace ? (
        <span className="ca-quick-botface">
          <SessionEmblem emblem={botFace.emblem} of={botFace.of} size={20} />
        </span>
      ) : (
        <span className="ca-quick-plus is-suggest">
          <Icon name={icon} size={12} stroke={2} />
        </span>
      )}
      <span className="ca-quick-row-main">
        <span className="ca-quick-row-title">
          {/* A suggestion to send to a session or open one names it, so it shows its emblem too. */}
          {(sg.kind === 'send' || sg.kind === 'open') && <SessionEmblem emblem={sg.session.emblem} of={sg.session.key} />}
          {said.title}
        </span>
        <span className="ca-quick-row-why">{said.why}</span>
      </span>
      {there && <DeviceBadge device={there} now={now} />}
      {said.where && <span className="ca-quick-row-where">{said.where}</span>}
      <span className={`ca-quick-sure is-${sureness(sg.p)}`}>{Math.round(sg.p * 100)}%</span>
    </>
  );
}

/** What stands in for a group of Jev's suggestions. */
interface StandIn {
  /** The last answer's suggestions, while the next is worked out. */
  last: SuggestRow[];
  describe: Describe;
  now: number;
  routing: boolean;
  routeProblem: string | null;
}

/** What a group of Jev's suggestions shows while it has none for what's typed: the last answer's,
 *  dimmed and doing nothing, while Jev works out the next; a line in a suggestion's shape before
 *  the first, so the rows under it don't move when suggestions come; and why, when Jev couldn't
 *  answer. Nothing when it has nobody to suggest. */
function SuggestedStandIn({ last: lastSuggested, describe, now, routing, routeProblem }: StandIn) {
  if (lastSuggested.length > 0) {
    return lastSuggested.map((r) => (
      <div key={r.key} role="option" aria-selected={false} aria-disabled="true" data-row={r.key} className="ca-quick-row is-suggest is-stale" onMouseDown={(e) => e.preventDefault()}>
        <SuggestionFace sg={r.s} describe={describe} now={now} />
        {/* No key while it does nothing; the column stays, so nothing beside it moves. */}
        <span className="ca-kbds" aria-hidden="true" />
      </div>
    ));
  }
  if (!routing && !routeProblem) return null;
  return (
    <div className={cx('ca-quick-row', 'is-suggest', 'is-note', routing && 'is-routing')}>
      <span className="ca-quick-plus is-suggest">
        <Icon name={routing ? 'sparkles' : 'alert'} size={12} stroke={2} />
      </span>
      <span className="ca-quick-row-main">
        <span className="ca-quick-row-title">{routing ? 'Working out who could take it…' : 'Couldn’t suggest who could take it'}</span>
        {!routing && <span className="ca-quick-row-why">{routeProblem}</span>}
      </span>
    </div>
  );
}

/** A group's heading: its name, how many there are of it when that's more than are listed, and for
 *  sessions the box that lists archived ones too. `working`: the next answer is being worked out while the last one's
 *  suggestions stand in. */
function GroupLabel({ s, word, count, working, withArchived, archivedFound, onArchived }: { s: RowSection; word: string; count: number; working: boolean; withArchived: boolean; archivedFound: number; onArchived: (() => void) | null }) {
  return (
    <div className={`ca-quick-glabel is-${s.group}`}>
      {word}
      {/* Jev's are as many as they are; the others can be more than are listed. */}
      {s.group === 'suggested' || s.group === 'likely' || s.group === 'otherwise'
        ? working && (
            <span className="ca-quick-glabel-routing" title="Working out who could take it…">
              <Icon name="sparkles" size={11} />
            </span>
          )
        : count > s.rows.length && <span>{count}</span>}
      {onArchived && (s.group === 'found' || s.group === 'sendto') && (
        <label
          className="ca-check ca-quick-archived"
          title={keysIn(withArchived ? 'Searches list archived sessions too, after the others that match as closely. ⇧⌘A leaves them out' : `Searches leave archived sessions out${archivedFound > 0 ? `; ${archivedFound} ${archivedFound === 1 ? 'matches' : 'match'} this one` : ''}. ⇧⌘A lists them`)}
          // The keyboard stays in the box.
          onMouseDown={(e) => e.preventDefault()}
        >
          <CheckBox checked={withArchived} onChange={onArchived} />
          Archived
          {archivedFound > 0 && <span className="ca-quick-archived-count">{archivedFound}</span>}
        </label>
      )}
    </div>
  );
}

/** The key that does a row: ⏎ while it's the one ⏎ does, else ⌘ and its number, down to the ninth;
 *  none where rows aren't numbered. */
function RowKeys({ n, active }: { n: number; active: boolean }) {
  if (active) return <Kbd keys={['⏎']} />;
  return n >= 1 && n <= 9 ? <Kbd keys={['⌘', String(n)]} /> : <span className="ca-kbds" aria-hidden="true" />;
}

/** One bot row in the quick panel: one a prompt is offered to (`handoff`, or `write` with nothing
 *  typed yet), with what it answers on,
 *  since the box's settings aren't its; an `@`
 *  mention completion candidate (`mention`), a target in Send to's Bots group (`bots`), or a
 *  stand-in bot found by search (`found`) or in a list of bots alone (`idle`). */
function BotRowView({ r, active, n, now, handlers, extraClass }: { r: BotRow; active: boolean; n: number; now: number; handlers: Record<string, unknown>; extraClass?: string }) {
  const isMention = r.group === 'mention';
  const isBlocked = !!r.mentionBlocked;
  const isSend = !isBlocked && (r.group === 'handoff' || r.group === 'bots');
  const waitingPrompt = !isBlocked && r.mentionPrompt !== undefined && !r.mentionPrompt.trim() && !(r.shots ?? 0) && !r.hasAttachment;
  const why = isBlocked
    ? r.mentionBlocked!
    : waitingPrompt
      ? `Type a message to send to ${r.bot.name}.`
      : standsIn(r)
        ? r.bot.takes?.trim() || r.bot.status?.line.trim() || 'No session · writing to it starts one'
        : botRowWhy(r.bot, r.session?.session ?? null, r.shots ?? 0);
  const titleText = r.mentionBlockedTitle ?? r.bot.name;
  const handle = r.mentionHandle ?? r.bot.slug;
  const where = r.group === 'handoff' || r.group === 'write' ? botRunsOn(r.bot, r.session?.session ?? null) : isMention ? `@${handle}` : `bot:${r.bot.slug}`;
  const tip = keysIn(
    isBlocked
      ? `${titleText}\n${why}`
      : isMention
        ? `${r.bot.name}\n${why}\n@${handle}${r.device ? ` · on ${r.device.name}` : ''}\n⇥ or ⏎ finishes @${handle} · ⌥⏎ shows the bot in the main window`
        : isSend
          ? `Hand it to ${titleText}\n${why}\nbot:${r.bot.slug}${r.device ? ` · on ${r.device.name}` : ''}\n⏎ sends it · ⌥⏎ shows the bot in the main window`
          : `${r.bot.name}\nbot:${r.bot.slug}${r.device ? ` · on ${r.device.name}` : ''}\n⏎ shows the bot in the main window`,
  );
  return (
    <div role="option" aria-selected={active} aria-disabled={isBlocked || undefined} className={cx('ca-quick-row', r.group === 'handoff' && 'is-suggest', active && 'is-active', (waitingPrompt || isBlocked) && 'is-disabled', extraClass)} title={tip} {...handlers}>
      {r.bot.face?.picture || r.bot.face?.emoji ? (
        <span className="ca-quick-botface">
          <SessionEmblem emblem={r.bot.face} of={r.session?.session.key ?? r.bot.id} size={20} />
        </span>
      ) : (
        <span className="ca-quick-plus is-suggest">
          <Icon name="robot" size={13} stroke={2} />
        </span>
      )}
      <span className="ca-quick-row-main">
        <span className="ca-quick-row-title">{isBlocked ? titleText : <Marked text={r.bot.name} marks={r.marks} />}</span>
        <span className="ca-quick-row-why">{why}</span>
      </span>
      {r.device && <DeviceBadge device={r.device} now={now} />}
      {!r.mentionBlockedTitle && where && <span className="ca-quick-row-where">{where}</span>}
      {r.p != null && <span className={`ca-quick-sure is-${sureness(r.p)}`}>{Math.round(r.p * 100)}%</span>}
      {active && isMention && <span className="ca-quick-row-tab ca-keyhint">{keysIn('⇥ Complete')}</span>}
      {active && isSend && r.group === 'bots' && <span className="ca-quick-row-tab ca-keyhint">Send</span>}
      {!isMention && !isBlocked && <RowKeys n={n} active={active && !waitingPrompt} />}
    </div>
  );
}

/** Row opening Send to (`⌘F`), last of who else a prompt could go to. */
function SendToRowView({ r, active, keyed, handlers, extraClass }: { r: SendToRow; active: boolean; keyed: boolean; handlers: Record<string, unknown>; extraClass?: string }) {
  const bots = r.bots ?? 0;
  const sessions = r.count - bots;
  const said = (n: number, one: string) => `${n} ${one}${n === 1 ? '' : 's'}`;
  return (
    <div
      role="option"
      aria-selected={active}
      className={cx('ca-quick-row', 'is-more', active && 'is-active', extraClass)}
      title={keysIn(`Lists every bot and session this prompt could go to, the suggested ones first, and finds one by its name, its worktree or what was said in it${keyed ? ' (⌘F)' : ''}`)}
      {...handlers}
    >
      <span className="ca-quick-plus">
        <Icon name="search" size={14} />
      </span>
      <span className="ca-quick-row-main">
        <span className="ca-quick-row-title">{bots > 0 ? 'Another bot or session…' : 'Another session…'}</span>
        <span className="ca-quick-row-why">{[bots > 0 && said(bots, 'bot'), said(sessions, 'session')].filter(Boolean).join(' · ')}</span>
      </span>
      {(active || keyed) && <Kbd keys={active ? ['⏎'] : ['⌘', 'F']} />}
    </div>
  );
}

/** A skill whose name is being typed: ⏎ finishes it. It has no menu of its own, and isn't dragged. */
function SkillRowView({ r, active, n, handlers }: { r: SkillRow; active: boolean; n: number; handlers: { 'data-row': string; onMouseDown: (e: React.MouseEvent) => void; onClick: (e: React.MouseEvent) => void } }) {
  return (
    <div
      role="option"
      aria-selected={active}
      className={cx('ca-quick-row', 'is-skill', active && 'is-active')}
      title={keysIn(`/${r.skill.name}${r.skill.hint ? ` ${r.skill.hint}` : ''}\n${r.skill.description}\n${r.lane ? `In ${r.lane.repo}` : `${r.accounts.join(', ')}’s own`}${r.skill.uses > 0 ? ` · run ${r.skill.uses} ${r.skill.uses === 1 ? 'time' : 'times'}` : ''}\n⏎ or ⇥ finishes the name; ${r.lane ? `a session on it starts in ${r.lane.repo}` : 'a session on it starts where the box is set to'}`)}
      data-row={r.key}
      onMouseDown={handlers.onMouseDown}
      onClick={handlers.onClick}
    >
      <span className="ca-quick-plus is-suggest">
        <Icon name="slash" size={13} stroke={2} />
      </span>
      <span className="ca-quick-row-main">
        <span className="ca-quick-row-title">
          <Marked text={`/${r.skill.name}`} marks={r.marks} />
          {r.skill.hint && <span className="ca-quick-row-hint"> {r.skill.hint}</span>}
        </span>
        <span className="ca-quick-row-why">{r.skill.description}</span>
      </span>
      <span className="ca-quick-row-where">{skillWhere(r)}</span>
      <RowKeys n={n} active={active} />
    </div>
  );
}

/** What a schedule's, a dashboard's or a board's row says: its name, its project, when it runs or
 *  was last written, and what its face is where it has one. */
function keptWords(r: ScheduleRow | DashboardRow | BoardRow, now: number): { name: string; project: string | null; age: string; tip: string } {
  if (r.kind === 'schedule') return { name: scheduleRowLabel(r.item), project: r.project, age: runsIn(r.item, now), tip: nextWords(r.item, now) };
  if (r.kind === 'dashboard') return { name: r.dashboard.name, project: r.dashboard.project, age: ago(r.dashboard.updatedAt, now), tip: `Written ${agoPhrase(r.dashboard.updatedAt, now)}` };
  return { name: r.board.name, project: r.board.project, age: '', tip: '' };
}

/** A schedule, a dashboard or a board: ⏎ shows it in the main window. */
function KeptRowView({ r, active, n, now, handlers, extraClass }: { r: ScheduleRow | DashboardRow | BoardRow; active: boolean; n: number; now: number; handlers: Record<string, unknown>; extraClass?: string }) {
  const said = keptWords(r, now);
  const mark = r.kind === 'schedule' ? scheduleMark(r.item) : null;
  return (
    <div role="option" aria-selected={active} className={cx('ca-quick-row', r.kind === 'schedule' && 'is-schedule', active && 'is-active', extraClass)} title={keysIn([said.name, r.why, said.tip, '⏎ shows it in the main window'].filter(Boolean).join('\n'))} {...handlers}>
      <span className="ca-quick-kind">
        <Icon name={typeOf(`${r.kind}s`).icon} size={15} />
      </span>
      <span className="ca-quick-row-main">
        <span className="ca-quick-row-title">
          {mark?.kind === 'emblem' && <SessionEmblem emblem={mark.emblem} of={mark.of} />}
          <Marked text={said.name} marks={r.marks} />
        </span>
        <span className="ca-quick-row-why">{r.why}</span>
      </span>
      {said.project && <span className="ca-quick-row-where">{said.project}</span>}
      <span className="ca-quick-row-age">{said.age}</span>
      <RowKeys n={n} active={active} />
    </div>
  );
}

/** One row of the list, as its kind is drawn. */
function QuickRow({ r, list }: { r: Row; list: RowsShown }) {
  const { active, numbered, now, route, lastRoute, sendLikely, describe, inWaiting } = list;
  const n = numbered ? numbered.indexOf(r) + 1 : 0;
  // What every row does with the pointer: hovering selects (the list's pointerAt, by the row's
  // data-row), a click does it, a right-click has the rest, and dragging it out of the panel pins
  // it to the desktop.
  const held = list.held(r.key);
  const handlers = {
    'data-row': r.key,
    onPointerDown: held.onPointerDown,
    onMouseDown: (e: React.MouseEvent) => e.preventDefault(),
    onClick: (e: React.MouseEvent) => list.click(r.key, e),
    onContextMenu: (e: React.MouseEvent) => {
      e.preventDefault();
      list.menu(r);
    },
  };
  if (r.kind === 'bot') {
    return <BotRowView r={r} active={active === r.key} n={n} now={now} handlers={handlers} extraClass={held.extraClass} />;
  }
  if (r.kind === 'suggest') {
    const said = describe(r.s);
    return (
      <div
        role="option"
        aria-selected={active === r.key}
        className={cx('ca-quick-row', 'is-suggest', active === r.key && 'is-active', held.extraClass)}
        title={keysIn(`${said.title}\n${said.why}\n${Math.round(r.s.p * 100)}% likely${route?.model ? `, from ${route.model} in ${route.ms} ms` : ''} · ⏎ does it${r.s.kind === 'bot' ? ' · ⌥⏎ shows the bot in the main window' : r.s.kind === 'send' ? ' · ⌥⏎ shows the session in the main window' : r.s.kind === 'open' && !r.s.lane.device ? ' · ⌥⏎ opens the session where it lives' : ''}`)}
        {...handlers}
      >
        <SuggestionFace sg={r.s} describe={describe} now={now} />
        <RowKeys n={n} active={active === r.key} />
      </div>
    );
  }
  if (r.kind === 'skill') return <SkillRowView r={r} active={active === r.key} n={n} handlers={handlers} />;
  if (r.kind === 'schedule' || r.kind === 'dashboard' || r.kind === 'board') return <KeptRowView r={r} active={active === r.key} n={n} now={now} handlers={handlers} extraClass={held.extraClass} />;
  if (r.kind === 'todo') {
    const t = r.item.todo;
    const opens = todoAgent(r.item) ? 'shows its session in the main window' : 'gets a session ready to start for it';
    return (
      <div
        role="option"
        aria-selected={active === r.key}
        className={cx('ca-quick-row', 'is-todo', active === r.key && 'is-active', held.extraClass)}
        title={keysIn(`${t.title || 'Untitled'}\n⏎ ${opens} · ⌥⏎ shows the todo in the main window`)}
        {...handlers}
      >
        <TodoGlyph status={t.status} waiting={r.waiting} />
        <span className="ca-quick-row-main">
          <span className="ca-quick-row-title">
            <Marked text={t.title || 'Untitled'} marks={r.marks} />
          </span>
          <span className="ca-quick-row-why">{todoWhy(r, now)}</span>
        </span>
        {r.item.lane ? <RowPlace project={r.item.lane.project} place={r.item.lane.callsign} /> : <span className="ca-quick-row-where">{t.project || 'No worktree'}</span>}
        <span className="ca-quick-row-age">{ago(r.item.lastActivity, now)}</span>
        <RowKeys n={n} active={active === r.key} />
      </div>
    );
  }
  if (r.kind === 'more') {
    return (
      <div
        role="option"
        aria-selected={active === r.key}
        className={cx('ca-quick-row', 'is-more', active === r.key && 'is-active', held.extraClass)}
        {...handlers}
      >
        <span className="ca-quick-plus">
          <Icon name="chevron-down" size={13} stroke={2} />
        </span>
        <span className="ca-quick-row-main">
          <span className="ca-quick-row-title">
            {r.count} more {r.count === 1 ? 'session' : 'sessions'}
          </span>
        </span>
        <RowKeys n={n} active={active === r.key} />
      </div>
    );
  }
  if (r.kind === 'sendto') {
    return <SendToRowView r={r} active={active === r.key} keyed={!!numbered} handlers={handlers} extraClass={held.extraClass} />;
  }
  if (r.kind === 'pr' || r.kind === 'review') {
    const pr = r.pr;
    return (
      <div
        role="option"
        aria-selected={active === r.key}
        className={cx('ca-quick-row', 'is-pr', active === r.key && 'is-active', held.extraClass)}
        title={keysIn(`${pr.title}\n${pr.repoSlug}#${pr.number} · ${pr.head}\n${r.kind === 'review' ? (r.group === 'merges' ? '⏎ opens it here to merge · ⌥⏎ shows it in the main window' : '⏎ reviews it here · ⌥⏎ shows it in the main window') : '⏎ shows it in the main window · ⌥⏎ opens it on GitHub'}`)}
        {...handlers}
      >
        <PrGlyph pr={pr} />
        <span className="ca-quick-row-main">
          <span className="ca-quick-row-title">
            <Marked text={pr.title} marks={r.marks} />
          </span>
          <span className="ca-quick-row-why">{prWhy(pr)}</span>
        </span>
        <RowPlace project={pr.project} place={pr.repo} />
        <span className="ca-quick-row-age">{ago(pr.updatedAt, now)}</span>
        <RowKeys n={n} active={active === r.key} />
      </div>
    );
  }
  const s2 = r.session;
  // In Send to, ⏎ does what a suggestion of it would (route.ts): it sends what's typed, or shows
  // a session that waits on you to answer.
  const sendsTo = r.group === 'sendto' ? toSessionSuggestion(r.lane, s2, r.p ?? 0) : null;
  const sendWords = sendsTo && describe(sendsTo);
  // One on another machine opens there, not from here, and is answered in Waiting on you only
  // while that lists it (Quick.tsx `answerSession`).
  const there = r.lane.device;
  const answers = inWaiting(r.lane);
  const tab = sendsTo ? (sendsTo.kind === 'send' ? 'Send' : 'Answer') : answers ? '⇥ Reply' : null;
  return (
    <div
      role="option"
      aria-selected={active === r.key}
      className={cx('ca-quick-row', active === r.key && 'is-active', held.extraClass, `is-${s2.status}`)}
      title={keysIn(
        sendsTo && sendWords
          ? `${sendWords.title}\n${sendWords.why}\n${sendWords.where}${r.p != null ? ` · ${Math.round(r.p * 100)}% likely${(route ?? lastRoute)?.model ? `, from ${(route ?? lastRoute)?.model}` : ''}` : ''}\n${sendsTo.kind === 'send' ? '⏎ sends it · ⌥⏎ shows the session in the main window' : '⏎ shows it in the main window · ⌥⏎ opens it where it lives'} · ⇥ answers it in Waiting on you`
          : there
            ? `${s2.title}\n${s2.account} · ${r.lane.callsign} · on ${there.name}\n⏎ shows it in the main window${answers ? ' · ⇥ answers it in Waiting on you' : ''}`
            : `${s2.title}\n${s2.account} · ${r.lane.callsign}\n⏎ shows it in the main window · ⇥ answers it in Waiting on you · ⌥⏎ opens it where it lives`,
      )}
      {...handlers}
    >
      <SessionGlyph s={s2} />
      <span className="ca-quick-row-main">
        <span className="ca-quick-row-title">
          <SessionEmblem emblem={s2.emblem} of={s2.key} />
          <Marked text={s2.title} marks={r.marks} />
        </span>
        {r.said ? (
          <SaidText said={r.said} className="ca-quick-row-why is-said" />
        ) : (
          <span className="ca-quick-row-why">{queueWants(s2, r.group === 'needs' || r.group === 'top' ? list.bots : undefined, now)}</span>
        )}
      </span>
      {s2.archived && (
        <Chip title="Archived: listed because searches list archived sessions too">
          <Icon name="archive" size={11} />
          Archived
        </Chip>
      )}
      <AheadChips of={s2} now={now} brief />
      <SnoozeChip until={s2.snoozedUntil} now={now} away="out of what waits on you" forRoom={s2.snoozedForRoom} />
      {there && <DeviceBadge device={there} now={now} />}
      {/* Every orchestrator is called Orchestrator: what it keeps watch over tells them apart. */}
      {s2.orchestrator ? <RowPlace lead={s2.account} project="" place={scopeWords(s2.orchestrator.project)} /> : <RowPlace lead={s2.account} project={r.lane.project} place={r.lane.callsign} />}
      {sendLikely && sendsTo && <span className={cx('ca-quick-sure', r.p != null && `is-${sureness(r.p)}`)}>{r.p != null ? `${Math.round(r.p * 100)}%` : ''}</span>}
      <span className="ca-quick-row-age">{ago(statusTime(s2), now)}</span>
      {active === r.key && tab && <span className="ca-quick-row-tab ca-keyhint">{keysIn(tab)}</span>}
      <RowKeys n={n} active={active === r.key} />
    </div>
  );
}

/** What a search that found nothing says, of everything or of the type the list keeps to. */
const noneWord = (type: QuickType | null) => (type ? `No ${typeWord(type)} match` : 'Nothing matches');

/** The notes under a group's rows. `sendList`: Send to's sessions, with how many there are in all. */
function GroupNotes({ s, type, foundNothing, archivedFound, withArchived, sendList, building }: { s: RowSection; type: QuickType | null; foundNothing: boolean; archivedFound: number; withArchived: boolean; sendList: { rows: unknown[]; count: number } | null; building: boolean }) {
  return (
    <>
      {s.group === (type ? FOUND_UNDER[type] : 'found') && foundNothing && (
        <p className="ca-quick-note">
          {archivedFound > 0 && !withArchived
            ? keysIn(`${noneWord(type)}, but ${archivedFound} archived ${archivedFound === 1 ? 'session does' : 'sessions do'}: ⇧⌘A lists ${archivedFound === 1 ? 'it' : 'them'}.`)
            : `${noneWord(type)}.`}
        </p>
      )}
      {s.group === 'sendto' && s.rows.length === 0 && (
        <p className="ca-quick-note">
          {archivedFound > 0 && !withArchived
            ? keysIn(`No session matches, but ${archivedFound} archived ${archivedFound === 1 ? 'one does' : 'ones do'}: ⇧⌘A lists ${archivedFound === 1 ? 'it' : 'them'}. Esc goes back to your prompt.`)
            : 'No session matches. Esc goes back to your prompt.'}
        </p>
      )}
      {s.group === 'sendto' && sendList && sendList.count > sendList.rows.length && (
        <p className="ca-quick-note">{sendList.count - sendList.rows.length} more: type more of what you’re looking for to find them.</p>
      )}
      {(s.group === 'found' || s.group === 'sendto') && building && <p className="ca-quick-note">Still reading what recent sessions said, so more may match in a moment.</p>}
    </>
  );
}

/** What the list's groups are drawn from, beside their rows. */
interface Sections {
  sections: RowSection[];
  rows: RowsShown;
  /** Who else a prompt could go to only grows while it goes to Jev (useTallest.ts). */
  suggestedGroup: RefObject<HTMLDivElement | null>;
  /** How many there are of a group, of which so many are listed. */
  count: (group: RowGroup, listed: number) => number;
  /** The last answer's suggestions in a group, while the next is worked out. */
  stale: (group: RowGroup) => SuggestRow[];
  routing: boolean;
  /** What's typed is a prompt, not a search. */
  asPrompt: boolean;
  routeProblem: string | null;
  foundNothing: boolean;
  /** Whether what's looked for takes in archived sessions; null where that isn't offered. */
  archived: { on: boolean; found: number; flip: () => void } | null;
  refocus: () => void;
  sendList: { rows: unknown[]; count: number } | null;
  building: boolean;
  /** The type of thing the list keeps to (quickTypes.ts). */
  type?: QuickType | null;
}

/** The list's groups, each under its heading, with what stands in for the suggestions that haven't
 *  come and the notes under it. */
export function QuickSections({ sections, rows, suggestedGroup, count, stale, routing, asPrompt, routeProblem, foundNothing, archived, refocus, sendList, building, type = null }: Sections) {
  return sections.map((s) => {
    const last = stale(s.group);
    const suggests = s.group === 'suggested';
    // The bots offered by default are there before Jev answers, so nothing need stand in with them.
    const awaits = !s.rows.some((r) => r.kind === 'suggest' || r.group === 'handoff');
    return (
      <div key={s.group} ref={suggests ? suggestedGroup : undefined} className="ca-quick-group" role="group" aria-label={groupWord(s.group, type)}>
        <GroupLabel
          s={s}
          word={groupWord(s.group, type)}
          count={count(s.group, s.rows.length)}
          working={routing && (last.length > 0 || (suggests && asPrompt))}
          withArchived={!!archived?.on}
          archivedFound={archived?.found ?? 0}
          onArchived={
            archived &&
            (() => {
              archived.flip();
              refocus();
            })
          }
        />
        {awaits && <SuggestedStandIn last={last} describe={rows.describe} now={rows.now} routing={suggests && routing && asPrompt} routeProblem={suggests ? routeProblem : null} />}
        {s.rows.map((r) => (
          <QuickRow key={r.key} r={r} list={rows} />
        ))}
        <GroupNotes s={s} type={type} foundNothing={foundNothing} archivedFound={archived?.found ?? 0} withArchived={!!archived?.on} sendList={sendList} building={building} />
      </div>
    );
  });
}
