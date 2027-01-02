// The Schedules view's list (App.tsx): a row for each schedule, laid out as todo and PR rows are
// (rows.css .is-item): what watches for its time, the emblem its sessions show, its name and when it
// runs, what it does, when it runs next, and how long ago it last ran. The box at the top makes one
// (ScheduleDialog.tsx); a row's menu is menus.ts `scheduleMenu`, and its panel (SchedulePanel.tsx)
// has the rest, the sessions its runs started or sent to among it, as a PR's or a todo's panel
// has theirs. Every row is under a section's heading, which folds it, as Todo's and PRs' are: the
// ones that go on running under Repeating, the ones that run once and haven't yet under One-off,
// and the paused ones under Paused after them, one-offs among them. After them, the schedules the
// harnesses keep themselves (a Claude Code session's loop, a Codex app automation), read only, each
// with the session it wakes; and last, folded, the finished ones (`scheduleSections`). The View
// menu over the list sorts the ones Codealong keeps (`SCHEDULE_SORTS`), puts each on two lines or
// one (`SCHEDULE_ROWS`: on one, its name, then when it runs and who it wakes as one quiet run of words
// that gives way first, and at the end what went wrong, how far off its next run is and its project),
// and groups them under the projects, repos or worktrees they run in, or the bots they wake
// (groups.ts, Groups.tsx; schedules.ts `scheduleListing`), each section's among themselves. Above
// them all, under Not run by this version, the ones in schedules.json this version can't read
// (schedules/unread.rs), which don't run: nothing folds them away.

import { useEffect, useRef, type KeyboardEvent, type ReactNode } from 'react';
import { ago, absolute } from '../format';
import { ALL_ROWS, groupOptions, groupsOf, noneLabel, type ListGroup } from '../groups';
import { HARNESS_WORD } from '../harness';
import { commandStand, doesWords, foldingSectionOf, lookFailed, nextWords, OUTCOME_WORD, scheduleMark, scheduleRowLabel, unreadKey, unreadName, whenIcon, type ScheduleListing, type ScheduleMark, type ScheduleSection, type ScheduleSort } from '../schedules';
import { neverRan, runsIn, scheduleWakes, scheduleWhen } from '../rowEnds';
import type { BotItem, HarnessSchedule, ScheduleItem, Session, UnreadSchedule } from '../types';
import { GroupBlock, useGroupDrag, type GroupActs } from './Groups';
import { rowsOptions, type ListOption } from './ListBar';
import { ProjectTile } from './RowEnd';
import { Chip, cx, Icon, Row, SectionHeader, SessionEmblem } from './primitives';

/** Sort's choices over Schedules (schedules.ts `ScheduleSort`): the finished keep the latest to
 *  finish first, and the harnesses' their own order. */
export const SCHEDULE_SORTS: ListOption<ScheduleSort>[] = [
  { id: 'next', label: 'Next run', icon: 'clock', title: 'Sort by next run: the soonest first, then the ones that watch, wait for an event or are paused' },
  { id: 'last', label: 'Last run', icon: 'history', title: 'Sort by last run: the one that ran latest first, then the ones that haven’t run' },
  { id: 'added', label: 'Added', icon: 'sort-descending-numbers', title: 'Sort by when added: the newest schedule first' },
  { id: 'name', label: 'Name', icon: 'sort-ascending-letters', title: 'Sort by name, from A to Z' },
];

/** Group by's choices over Schedules (groups.ts): as the other lists', and by the bot each wakes. */
export const SCHEDULE_GROUPS = groupOptions<'bot'>('schedules', 'Repeating, One-off and Paused', [
  { id: 'bot', label: 'Bot', icon: 'robot', title: 'Group by bot: each bot once, with the schedules that wake it under it' },
]);

/** What the heading over schedules in no worktree says: the ones that start a chat of their own,
 *  or whose worktree is gone. */
export const SCHEDULE_NONE = 'No worktree';

export const SCHEDULE_ROWS = rowsOptions('under each schedule, what it does and when it runs next', 'each schedule with what it does and when it runs next at the end');

export interface SchedulesViewProps {
  /** The schedules Codealong keeps, as the view lists them: sorted, and grouped when it's grouped. */
  listing: ScheduleListing;
  /** What a group's heading does, when the list is grouped. */
  groupActs: GroupActs;
  /** Sorted by when added, a row's age says when it was added rather than when it last ran. */
  sort: ScheduleSort;
  /** Each row on one line, what it does and when next at its end. */
  slim: boolean;
  /** The schedules the harnesses keep themselves, as far as the project shows them. */
  harnessItems: HarnessSchedule[];
  /** The ones in schedules.json this version can't read, which don't run. */
  unreadItems?: UnreadSchedule[];
  /** Why the schedules' files don't read, while they don't. */
  problem?: string;
  now: number;
  /** The schedule selected, by its id, or a harness's, by its key. */
  selectedId: string | null;
  /** A session picked in its panel shows meanwhile, and its schedule's row isn't selected. */
  sessionShown: boolean;
  /** A session's title by its key, for what a schedule sends to. */
  sessionTitle: (key: string) => string | null;
  /** A session by its key, for the emblem of one a harness schedule wakes. */
  sessionOf?: (key: string) => { session: Session } | null;
  /** A bot's name by its id, for a schedule that wakes one (`To::Bot`). */
  botName?: (id: string) => string | null;
  /** A bot by its id, for the face of one a schedule wakes (`To::Bot`). */
  botOf?: (id: string) => BotItem | undefined;
  /** The project a schedule is in (schedules.ts `scheduleProject`). */
  projectOf?: (item: ScheduleItem) => string | null;
  /** The finished schedules are listed, not folded away. */
  showFinished: boolean;
  onToggleFinished: () => void;
  onSelect: (id: string) => void;
  onEdit: (item: ScheduleItem) => void;
  onMenu: (item: ScheduleItem) => void;
  /** Opens a harness's schedule where it lives: its link, else its session. */
  onOpenHarness: (h: HarnessSchedule) => void;
}

/** A row's element id, from its schedule's. */
export const scheduleRowId = (id: string) => `schedule-${id}`;

/** One of the list's rows, in order: a schedule, a harness's, or one this version can't read. */
type Entry = { id: string; item?: ScheduleItem; harness?: HarnessSchedule; unread?: UnreadSchedule };

/**
 * Opens the folded section the selected schedule is in (schedules.ts `foldingSectionOf`), once for
 * each schedule and section it's in: selected there (shown from a session, say) or moved there
 * (paused), since the schedule selected never folds away. Folded again while it's still there, the
 * section stays folded.
 */
export function useSelectedSectionOpen(section: string | null, selectedId: string | null, acts: Pick<GroupActs, 'sectionFolded' | 'onOpenSection'>) {
  const openedFor = useRef<string | null>(null);
  const shut = !!section && !!acts.sectionFolded?.(section);
  useEffect(() => {
    const at = `${selectedId}#${section}`;
    if (openedFor.current === at) return;
    openedFor.current = at;
    if (section && shut) acts.onOpenSection?.(section);
  }, [selectedId, section, shut, acts]);
}

/** A section of the schedules under its heading, which folds it (`onFold`, none while a search
 *  opens it), or with no `label` under none, which nothing folds; none without a schedule in it. */
function FoldingSection({ label, count, hint, folded = false, onFold, rows }: { label?: string; count: number; hint?: string; folded?: boolean; onFold?: () => void; rows: () => ReactNode }) {
  if (count === 0) return null;
  return (
    <section className="ca-bayblock">
      {label && <SectionHeader label={label} count={count} hint={hint} folded={folded} onToggle={onFold} />}
      {!folded && <div className="ca-bay-lanes">{rows()}</div>}
    </section>
  );
}

/** A row's quiet words after its name: when it runs, and on one line who or what it wakes, one run
 *  of words that gives way before anything else on the line (rows.css .ca-lane-detail). */
function ScheduleDetail({ when, wakes, title }: { when: string; wakes?: string | null; title?: string }) {
  return (
    <span className="ca-lane-detail" title={title}>
      {when}
      {wakes && ` · ${wakes}`}
    </span>
  );
}

/** The end of a row on one line (RowEnd.css): what went wrong, how far off its next run is, in a
 *  column so times read down it, and its project. */
function LineEnd({ chips, next, title, project, children }: { chips: ReactNode; next: string; title: string; project: string | null; children?: ReactNode }) {
  return (
    <span className="ca-rowend">
      <span className="ca-rowend-words">
        {children && <span className="ca-rowend-word">{children}</span>}
        <span className="ca-rowend-who">{chips}</span>
      </span>
      <span className="ca-schedrow-next is-column" title={title}>
        {next}
      </span>
      <ProjectTile project={project} />
    </span>
  );
}

/** What sits before a schedule's name on its row (schedules.ts `scheduleMark`): the emblem of what
 *  it wakes, or a quiet 16px icon slot where there is none (a shell command, or a bot with no face). */
function ScheduleRowMark({ mark }: { mark: ScheduleMark | null }) {
  if (!mark) return null;
  if (mark.kind === 'emblem') return <SessionEmblem emblem={mark.emblem} of={mark.of} />;
  return (
    <span className="ca-schedmark" title={mark.title} aria-hidden="true">
      <Icon name={mark.icon} size={14} />
    </span>
  );
}

/** What went wrong with a schedule, or what it waits for, as its row's chips. */
function ScheduleChips({ item: s }: { item: ScheduleItem }) {
  const last = s.runs[0];
  const done = s.finished != null;
  const stand = done ? null : commandStand(s);
  return (
    <>
      {stand && (
        <Chip className={stand.denied ? 'ca-schedrow-queued' : 'ca-schedrow-asks'} title={stand.title}>
          {stand.text}
        </Chip>
      )}
      {!done && s.problem && (
        <Chip className="ca-schedrow-problem" title={s.problem}>
          Can’t run
        </Chip>
      )}
      {last?.outcome === 'failed' && (
        <Chip className="ca-schedrow-problem" title={last.said}>
          Last run failed
        </Chip>
      )}
      {lookFailed(s) && (
        <Chip className="ca-schedrow-problem" title={s.check?.said}>
          Last look failed
        </Chip>
      )}
      {s.queued && (
        <Chip className="ca-schedrow-queued" title={`Waiting for its session’s turn to end: ${s.queued.why.join('; ')}`}>
          <Icon name="hourglass" size={11} />
          Waiting
        </Chip>
      )}
    </>
  );
}

/** What a schedule's row starts with: done, in trouble, off, or what it goes by. */
function rowGlyph(s: ScheduleItem): string {
  if (s.finished != null) return 'check';
  if (s.problem) return 'alert';
  if (s.paused || commandStand(s)?.denied) return 'player-pause';
  return s.orchestrates ? 'compass' : whenIcon(s.when);
}

/** One a harness keeps itself, read only: a click selects it, and a double-click opens it where it
 *  lives. */
function HarnessRow({ h, now, slim, selected, sessionOf, onSelect, onOpenHarness }: { h: HarnessSchedule; now: number; slim: boolean; selected: boolean; sessionOf?: (key: string) => { session: Session } | null; onSelect: (id: string) => void; onOpenHarness: (h: HarnessSchedule) => void }) {
  const target = h.session ? sessionOf?.(h.session) : null;
  const next = h.paused ? 'Paused' : nextWords({ paused: false, nextAt: h.nextAt, when: { kind: 'time', rule: '' } }, now);
  const does = (
    <span className="ca-schedrow-does" title={`${h.lasts}\n\n${h.prompt}`}>
      {HARNESS_WORD[h.harness]} {h.kind.toLowerCase()}
    </span>
  );
  const chips = (
    <>
      {h.problem && (
        <Chip className="ca-schedrow-problem" title={h.problem}>
          Can’t run
        </Chip>
      )}
      {/* Its account last, as a session's is. */}
      <Chip title={`On ${h.account}`}>{h.account}</Chip>
    </>
  );
  return (
    <Row
      id={scheduleRowId(h.key)}
      label={h.name}
      selected={selected}
      className={cx('ca-lane', 'is-item', 'ca-schedrow', 'is-harness', slim && 'is-slim', h.paused && 'is-paused', !!h.problem && 'is-problem')}
      onSelect={() => onSelect(h.key)}
      onOpen={() => onOpenHarness(h)}
    >
      <div className="ca-seg ca-seg-glyph">
        <Icon name={h.problem ? 'alert' : h.paused ? 'player-pause' : 'clock'} size={14} className="ca-schedrow-glyph" />
      </div>
      <div className="ca-seg ca-seg-main">
        <div className="ca-lane-line1">
          {target?.session.emblem && <SessionEmblem emblem={target.session.emblem} of={target.session.key} />}
          <span className="ca-lane-headline ca-schedrow-name">{h.name}</span>
          <ScheduleDetail when={h.whenWords} wakes={slim ? `${HARNESS_WORD[h.harness]} ${h.kind.toLowerCase()}` : null} title={`${h.lasts}\n\n${h.prompt}`} />
          {slim && <LineEnd chips={chips} next={runsIn(h, now)} title={next} project={null} />}
        </div>
        {!slim && (
          <div className="ca-lane-line2">
            {does}
            <span className="ca-chips ca-lane-lead">{chips}</span>
            {next && <span className="ca-lane-right ca-schedrow-next">{next}</span>}
          </div>
        )}
      </div>
      <div className="ca-seg ca-seg-age" />
    </Row>
  );
}

/** One this version can't read: what it's called, why it doesn't read, and that it doesn't run. */
function UnreadRow({ item: u, slim, selected, botName, onSelect }: { item: UnreadSchedule; slim: boolean; selected: boolean; botName?: (id: string) => string | null; onSelect: (id: string) => void }) {
  const key = unreadKey(u);
  const kept = <span className="ca-schedrow-does">{u.bot ? `Wakes ${botName?.(u.bot) ?? u.bot}` : 'Kept as it is in schedules.json'}</span>;
  return (
    <Row id={scheduleRowId(key)} label={unreadName(u)} selected={selected} className={cx('ca-lane', 'is-item', 'ca-schedrow', 'is-unread', slim && 'is-slim', 'is-problem')} onSelect={() => onSelect(key)}>
      <div className="ca-seg ca-seg-glyph">
        <Icon name="alert" size={14} className="ca-schedrow-glyph" />
      </div>
      <div className="ca-seg ca-seg-main">
        <div className="ca-lane-line1">
          <span className="ca-lane-headline ca-schedrow-name">{unreadName(u)}</span>
          <ScheduleDetail when={u.why} />
          {slim && <LineEnd chips={null} next="" title="" project={null}>Not run</LineEnd>}
        </div>
        {!slim && (
          <div className="ca-lane-line2">
            {kept}
            <span className="ca-lane-right ca-schedrow-next">Not run</span>
          </div>
        )}
      </div>
      <div className="ca-seg ca-seg-age" />
    </Row>
  );
}

export function SchedulesView(props: SchedulesViewProps) {
  const { listing, groupActs, sort, slim, harnessItems, unreadItems = [], problem, now, selectedId, sessionShown, sessionTitle, sessionOf, botName, botOf, projectOf, showFinished, onToggleFinished, onSelect, onEdit, onMenu, onOpenHarness } = props;
  const list = useRef<HTMLDivElement>(null);
  const { grouped } = listing;
  const allGroups = grouped ? groupsOf(grouped) : [];
  const groupDrag = useGroupDrag(allGroups, groupActs);
  const reorderCount = grouped ? grouped.groups.filter((g) => g.key !== '').length : 0;
  const section = (id: ScheduleSection['id']) => listing.sections.find((x) => x.id === id)?.rows ?? [];
  // A section's groups, grouped; none for one with no row.
  const groupsIn = (id: ScheduleSection['id']) => (id === 'active' ? (grouped?.groups ?? []) : (grouped?.apart.find((x) => x.id === id)?.groups ?? []));
  // A section folds under its heading as a group does (groupPrefs.ts `sectionFold`), and Finished
  // as it always has: out of sight each launch until you open it. Searching opens the rest. With no
  // groups the one with no heading has nothing to fold it.
  const shut = (id: ScheduleSection['id'] | 'harness') => (id === 'finished' ? !showFinished : !!groupActs.sectionFolded?.(id));
  const foldFor = (id: ScheduleSection['id'] | 'harness') => {
    const fold = groupActs.onFoldSection;
    return id === 'finished' ? onToggleFinished : fold && (() => fold(id));
  };
  // A section's rows as it draws them: in its groups' order, collapsed and folded rows left out.
  const drawn = (id: ScheduleSection['id']) => (shut(id) ? [] : grouped ? groupsIn(id).flatMap((g) => (groupActs.collapsed?.(g) ? [] : g.rows)) : section(id));
  const finished = section('finished');
  useSelectedSectionOpen(foldingSectionOf(listing.sections, harnessItems, selectedId), selectedId, groupActs);
  const entries: Entry[] = [
    ...unreadItems.map((u) => ({ id: unreadKey(u), unread: u })),
    ...drawn(ALL_ROWS),
    ...drawn('active'),
    ...drawn('oneOff'),
    ...drawn('paused'),
    ...(shut('harness') ? [] : harnessItems.map((h) => ({ id: h.key, harness: h }))),
    ...drawn('finished'),
  ].map((x) => ('harness' in x || 'unread' in x ? x : { id: x.id, item: x }));
  // While a session picked in its panel shows, the arrows go on from its schedule.
  const selectedEntry = entries.find((x) => x.id === selectedId);
  // ↑ ↓ through the schedules; Return changes a schedule, or opens a harness's where it lives. A
  // button takes its own.
  const keys = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.target instanceof HTMLButtonElement) return;
    const i = selectedEntry ? entries.indexOf(selectedEntry) : -1;
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      const next = entries[Math.min(entries.length - 1, Math.max(0, i + (e.key === 'ArrowDown' ? 1 : -1)))];
      if (next) onSelect(next.id);
    } else if (e.key === 'Enter' && selectedEntry && !sessionShown) {
      e.preventDefault();
      if (selectedEntry.item) onEdit(selectedEntry.item);
      else if (selectedEntry.harness) onOpenHarness(selectedEntry.harness);
    }
  };
  const scheduleRow = (s: ScheduleItem) => {
    const last = s.runs[0];
    const next = nextWords(s, now);
    const done = s.finished != null;
    const does = (
      <span className="ca-schedrow-does" title={s.run.prompt}>
        {doesWords(s, sessionTitle, botName)}
      </span>
    );
    const chips = <ScheduleChips item={s} />;
    const added = sort === 'added';
    return (
      <Row
        key={s.id}
        id={scheduleRowId(s.id)}
        label={scheduleRowLabel(s)}
        selected={s.id === selectedId && !sessionShown}
        className={cx('ca-lane', 'is-item', 'ca-schedrow', slim && 'is-slim', (s.paused || done || !!commandStand(s)?.denied) && 'is-paused', !done && !!s.problem && 'is-problem')}
        onSelect={() => onSelect(s.id)}
        onOpen={() => onEdit(s)}
        onMenu={() => onMenu(s)}
      >
        <div className="ca-seg ca-seg-glyph">
          <Icon name={rowGlyph(s)} size={14} className="ca-schedrow-glyph" />
        </div>
        <div className="ca-seg ca-seg-main">
          <div className="ca-lane-line1">
            <ScheduleRowMark mark={scheduleMark(s, { botOf })} />
            <span className="ca-lane-headline ca-schedrow-name">{s.name}</span>
            {slim ? <ScheduleDetail when={scheduleWhen(s, now)} wakes={scheduleWakes(s, sessionTitle, botName)} title={`${s.whenWords} · ${doesWords(s, sessionTitle, botName)}\n\n${s.run.prompt}`} /> : <ScheduleDetail when={s.whenWords} />}
            {slim && (
              <LineEnd chips={chips} next={done ? '' : runsIn(s, now)} title={next} project={projectOf?.(s) ?? null}>
                {neverRan(s) && 'Not run yet'}
              </LineEnd>
            )}
          </div>
          {!slim && (
            <div className="ca-lane-line2">
              {does}
              <span className="ca-chips ca-lane-lead">{chips}</span>
              {next && <span className="ca-lane-right ca-schedrow-next">{next}</span>}
            </div>
          )}
        </div>
        <div className="ca-seg ca-seg-age" title={added ? `Added ${absolute(s.createdAt)}${last ? `; ${OUTCOME_WORD[last.outcome].toLowerCase()} ${absolute(last.at)}` : ''}` : last ? `${OUTCOME_WORD[last.outcome]} ${absolute(last.at)}: ${last.why}` : 'Hasn’t run yet'}>
          {added ? ago(s.createdAt, now) : last ? ago(last.at, now) : ''}
        </div>
      </Row>
    );
  };
  // A group of schedules under its project's, repo's or worktree's heading, which shows the
  // worktree in place of the schedule's panel (mainGroups.ts `groupActsOf`).
  const groupBlock = (g: ListGroup<ScheduleItem>, index: number | null) => (
    <GroupBlock key={`group:${g.key}`} g={g} acts={groupActs} now={now} rows={false} drag={index != null ? groupDrag.rowProps(g.key, index, reorderCount) : undefined} none={noneLabel(g.by, SCHEDULE_NONE)}>
      {g.rows.map(scheduleRow)}
    </GroupBlock>
  );
  const rowsOf = (id: ScheduleSection['id']): ReactNode =>
    grouped ? groupsIn(id).map((g, i) => groupBlock(g, id === 'active' && g.key ? i : null)) : section(id).map(scheduleRow);
  return (
    <>
      {problem && (
        <div className="ca-schedproblem" role="alert">
          <Icon name="alert" size={14} />
          <span>{problem}</span>
        </div>
      )}
      {listing.sections.every((x) => x.rows.length === 0) && harnessItems.length === 0 && unreadItems.length === 0 ? (
        <div className="ca-board-empty">
          No schedules yet. A schedule starts a session, or sends one a message, at the times you give it, when a command it runs prints something new, when a PR merges or a todo is ready, or when a script fires it.
        </div>
      ) : (
        <div
          role="listbox"
          aria-label="Schedules"
          tabIndex={0}
          ref={list}
          className="ca-board-list ca-schedlist"
          data-drag-list
          aria-activedescendant={selectedEntry && !sessionShown ? scheduleRowId(selectedEntry.id) : undefined}
          onKeyDown={keys}
        >
          <FoldingSection label="Not run by this version" count={unreadItems.length} hint="It can’t read them, and keeps them as they are" rows={() => unreadItems.map((u) => <UnreadRow key={unreadKey(u)} item={u} slim={slim} selected={unreadKey(u) === selectedId && !sessionShown} botName={botName} onSelect={onSelect} />)} />
          <FoldingSection count={section(ALL_ROWS).length} rows={() => rowsOf(ALL_ROWS)} />
          <FoldingSection label="Repeating" count={section('active').length} folded={shut('active')} onFold={foldFor('active')} rows={() => rowsOf('active')} />
          <FoldingSection label="One-off" count={section('oneOff').length} folded={shut('oneOff')} onFold={foldFor('oneOff')} rows={() => rowsOf('oneOff')} />
          <FoldingSection label="Paused" count={section('paused').length} folded={shut('paused')} onFold={foldFor('paused')} rows={() => rowsOf('paused')} />
          <FoldingSection label="Kept by their harnesses" count={harnessItems.length} hint="Read only: change them where they live" folded={shut('harness')} onFold={foldFor('harness')} rows={() => harnessItems.map((h) => <HarnessRow key={h.key} h={h} now={now} slim={slim} selected={h.key === selectedId && !sessionShown} sessionOf={sessionOf} onSelect={onSelect} onOpenHarness={onOpenHarness} />)} />
          <FoldingSection label="Finished" count={finished.length} folded={shut('finished')} onFold={foldFor('finished')} rows={() => rowsOf('finished')} />
          {groupDrag.ghost}
        </div>
      )}
    </>
  );
}
