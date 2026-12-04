// A session's header, the same wherever the session is shown with its conversation: its panel in
// the main window, the floating bar's peek and the waiting window (SessionPanel.tsx puts
// it over the conversation in all three). It keeps to a few lines so the conversation has the room:
// the title with the ways to open it and act on it (its folder in your terminal and your editors
// among them), one line of where it stands and where it works (its project too, where the window
// lists every project: ProjectSaid.tsx), and one of the PRs it worked on
// (each one's card on hover), the latest page on the web it made (ArtifactBits.tsx) and the todo
// it's on. The rest is in Details and the ⋯ menu. Merge and done… for a PR's primary session is
// on the strip over it where there's one (SessionPanel.tsx `QueueStrip`), and in its menu.
//
// Its account (the harness's name alone didn't say which of its accounts) is in the reply box's
// foot, beside where you write to it (SessionReply.tsx); where there's no box, as for a session on a
// device that can't be reached, it ends the line of where it stands, as it does on a row.
//
// A session that came of another (a fork, or started by its agent) names it in a line over the
// title, and the latest of what came of it hangs under the title with its status; a quiet
// "+N more" beside it lists the rest (lineage.ts `cameLines`). What came of it is the sessions
// it was forked into and the ones its agent started, its helpers among them; its headless runs,
// together on one line with how many; its side conversations (SideStrip.tsx); and the starts its
// agent asked for whose sessions aren't here yet, starting, or stuck on what their terminal shows
// (starting.rs). A click shows a session, a right-click gives its menu; a side conversation
// shows above the box; a start has nothing to show yet, so its tooltip says where it is. The pages it
// made go the same way under its links: the latest one's chip, and "+N more" for the rest.
//
// A session Codealong runs lives in the main window's panel, so there its Open button doesn't
// offer to show what's already showing: it leads with its folder in your editor. Elsewhere it
// says Show in main window, which brings the panel up. Any other session shown as a card (the
// notch, the peek, a kept session, the waiting window) has Main window beside its Open button,
// which brings that panel up on it as Open in main window in its ⋯ menu does: the menu alone hid
// it. It's the icon alone where the card is narrow (the peek). In a kept session's window it brings
// the main window forward on the session while leaving the kept window open.
//
// A window says what it can do by what it passes: the main window can expand the panel and pop
// the session out into a window of its own, the peek can keep the session on the desktop (the
// same window) and a session kept there can be closed, and Rename in a menu shows the name as a
// field, as a double-click on the name does. The rest of what can be done to it (snoozing,
// archiving, pinning) is in its ⋯ menu, which a right-click anywhere on the header gives too, so
// the row of buttons stays short and is the same in every window. A PR and a session the header
// names keep their own menus, and the name's field its copy and paste. What a window doesn't know
// (the PRs, the todos, the sessions around it) it leaves out, and that line isn't there.

import { useEffect, useMemo, useRef, useState } from 'react';
import { accountLimitPhrase, accountLimitSnoozeable, accountLimitSnoozeTitle, accountLimitWords, type AccountLimit } from '../accountLimit';
import { below } from '../contextMenu';
import { folderTargets, opensInEditor, useEditorIcons } from '../editors';
import { absolute, ago, agoPhrase, duration, middleTruncate, tildePath } from '../format';
import { sessionName, sessionPlace } from '../harness';
import { apiErrorWords, archivedShows, cutOffWords, endedOnApiError, endedPhrase, endedSignedOut, limitPhrase, limitWords, raisedBy, seenable, setAside, sideTitle, signedOutWords } from '../lanes';
import { hearingShows } from '../listening';
import { cameLines, cameLineWords, cameWord, originWord, startingState, startingTitle, type CameLine, type Kin, type Lineage } from '../lineage';
import { CHORDS, chordKeys, chordSigns, type SessionActions } from '../menus';
import { scopeWords } from '../orchestrators';
import { BotChips, BotLine, type BotFaceShown } from './BotFace';
import { showSide } from '../side';
import { AUTO_SNOOZE_CHORD, limitSnoozeTitle, snoozedWords, suggestedIn, suggestedSnooze } from '../snooze';
import { sessionTokens } from '../api';
import { cacheShare, money, tokenCount, totalTokens } from '../spend';
import type { Board, BotItem, DeviceView, Label, Lane, Pr, Session, SessionSpent, SideGlance, Starting, Target, Todo } from '../types';
import { closedWord, isOpen, newId, nextColor, panelTodos, STATUS_WORD as TODO_WORD } from '../todos';
import { ArtifactChip } from './ArtifactBits';
import { BackgroundChip, BackgroundList } from './BackgroundBits';
import { BrowserTabChip, tabOverflowLine, tabTarget } from './BrowserTabBits';
import { DeviceBadge } from './DeviceBadge';
import { InsightChips } from './InsightBits';
import { OtherOwnerChips, PeerTalkChips, TodoOwnerTag } from './PeerTalkBits';
import { LabelPicker } from './LabelPicker';
import { ModeLabel } from './ModeLabel';
import { OpenInMenu } from './Inspector';
import { PreviewChip } from './PreviewBits';
import { ProjectIcon, ProjectPrefix, useProjectAvatar } from './ProjectSaid';
import { PrChipCard } from './PrLink';
import { AccountLabel, BranchLabel, Button, cx, HarnessChip, headerMenu, Icon, PanelBack, STATUS_WORD, SessionEmblem, SessionGlyph, type PanelBackTo } from './primitives';
import { runFolder } from './RunButton';
import { AddChip, LabelChip, TodoGlyph } from './TodoBits';
import { keysIn } from '../platform';

/** The PRs it worked on, and the pages it made, each shown as chips before a "+N": a long session
 *  can have made many of either. */
const CHIPS_SHOWN = 3;

/** "+N" after the first few of a session's PRs or pages, naming the rest on hover. A click shows
 *  them all as chips beside the others. */
function MoreChips({ names, onShow }: { names: string[]; onShow: () => void }) {
  return (
    <button type="button" className="ca-linkbtn ca-sessinsp-more" title={names.join('\n')} onClick={onShow}>
      +{names.length}
    </button>
  );
}

export interface SessionHeaderProps {
  lane: Lane;
  session: Session;
  /** The terminal's name and the editors installed, for the ways to open it. */
  apps: Board['apps'];
  now: number;
  /** Opens one of its worktree's targets: the session where it lives, or its folder in an editor. */
  onOpen: (targetId: string) => void;
  /** Shows its worktree; without it the worktree's name is only said. */
  onShowLane?: (lane: Lane) => void;
  /** The PRs it worked on (lanes.ts `sessionPrs`), each a chip that shows it in Codealong
   *  (`onShowPr`) and opens it on GitHub on a double-click (`onOpenPr`), or on a click without
   *  `onShowPr`, with its menu on a right-click. */
  prs?: Pr[];
  onShowPr?: (pr: Pr) => void;
  onOpenPr?: (pr: Pr) => void;
  onPrMenu?: (pr: Pr) => void;
  todos?: Todo[];
  onShowTodo?: (todo: Todo) => void;
  /** The session it came from and the ones that came of it (`Session.origin`), those on the board:
   *  the one it came from over the title, the ones that came of it under it, each showing itself
   *  on a click and its own menu on a right-click. */
  lineage?: Lineage;
  /** The schedule it came from (schedules.ts `scheduleBySession`), said over the title where
   *  nothing else is; `onShowSchedule` shows it in the Schedules view. */
  schedule?: { id: string; name: string } | null;
  onShowSchedule?: (id: string) => void;
  /** The bot whose session it is (bots.ts), as the board has it, and which of the panel's faces
   *  shows: its conversation or its bot (BotFace.tsx), switched over the conversation. */
  bot?: BotItem;
  botFace?: BotFaceShown;
  onBotFace?: (face: BotFaceShown) => void;
  onShowSession?: (lane: Lane, session: Session) => void;
  onSessionMenu?: (lane: Lane, session: Session) => void;
  /** Opens a pending start's panel (`Board.starting`, StartingPanel.tsx), and its menu on right-click. */
  onShowStarting?: (starting: Starting) => void;
  onStartingMenu?: (starting: Starting) => void;
  /** The session's menu (menus.ts): from the ⋯ button, below it, and at the pointer from a
   *  right-click on the header. */
  onMenu?: (at?: { x: number; y: number }) => void;
  /** Marks a finished turn seen, where the window does more than the action alone (the main
   *  window goes on to the next); else `actions.seen` does. */
  onSeen?: () => void;
  /** The session's actions (menus.ts), as its menu has them: the check marks it seen with them
   *  where the window doesn't say how. */
  actions?: SessionActions;
  /** The strip above has Seen (SessionPanel.tsx `QueueStrip`), so the header leaves out its check:
   *  where there's no strip (the peek, a kept session, the canvas) the check is the one button. */
  seenAbove?: boolean;
  /** Keeps the session on the desktop, from the bar's peek or the notch (kept.rs); `keepTitle`
   *  says how, where it isn't the peek's way. */
  onKeep?: () => void;
  keepTitle?: string;
  /** Pops it out of the main window's panel into a window of its own (kept.rs `pop_session`), the
   *  window the peek's Keep makes: the panel's way to what Keep does. When `poppedOut` is true,
   *  the window is already open and clicking brings it forward. */
  onPopOut?: () => void;
  poppedOut?: boolean;
  /** Puts the card away: the peek, or a session kept on the desktop, which leaves it.
   *  `closeTitle` says how, where it isn't a kept session's way. */
  onClose?: () => void;
  closeTitle?: string;
  /** Its name is a field, ready to change; `onRename` hears the new one, or null when it's left
   *  as it was. */
  renaming?: boolean;
  onRename?: (name: string | null) => void;
  /** The device it's on, when that's another of yours: it opens there. */
  device?: DeviceView | null;
  /** Shown from somewhere to go back to (a PR's or a todo's panel). */
  back?: PanelBackTo;
  /** In Sessions: whether the panel takes the whole window, and the way to switch. */
  maximized?: boolean;
  onMaximize?: () => void;
  /** In a card short of room (the peek, the waiting window): Details is left to the main window, so
   *  the title keeps its place beside the buttons. */
  compact?: boolean;
  /** The reply box under the conversation names its account, so the header doesn't. */
  accountBelow?: boolean;
  /** In the main window's panel, which is where a session Codealong runs lives. */
  inMain?: boolean;
  /** Asks which account to move it to (MoveAccount.tsx), from the box a usage limit or a cut-off
   *  turn puts under the header, where it can move. */
  onMove?: () => void;
  /** Active account-level usage limit that a new turn on this session would hit, when this
   *  session's own last turn didn't stop at a limit (accountLimit.ts `accountLimitFor`). */
  accountLimit?: AccountLimit | null;
}

/** Move… in the box a usage limit, cut-off turn or API error puts under the header: it asks which
 *  account or agent to move or hand off to. */
function MoveButton({ onMove }: { onMove: () => void }) {
  return (
    <Button size="sm" title="Move or hand off to another account or agent" onClick={onMove}>
      Move…
    </Button>
  );
}

/** A session's name as a field: ⏎ keeps what's typed, Escape leaves the name as it was, and so
 *  does clicking away without changing it. Clicking away after changing it keeps the change, as
 *  renaming a file in the Finder does. */
function NameField({ title, onDone }: { title: string; onDone: (name: string | null) => void }) {
  // The title it opened on: one the board changes meanwhile isn't a change of yours.
  const [opened] = useState(title);
  const [name, setName] = useState(title);
  const done = useRef(false);
  const finish = (next: string | null) => {
    if (done.current) return;
    done.current = true;
    onDone(next);
  };
  // Left as it was, a title the board cut short isn't taken for a new name.
  const keep = () => finish(name !== opened ? sessionName(name) || null : null);
  return (
    <input
      className="ca-sessinsp-name"
      aria-label="Name"
      value={name}
      autoFocus
      spellCheck={false}
      onFocus={(e) => e.currentTarget.select()}
      onChange={(e) => setName(e.target.value)}
      onKeyDown={(e) => {
        if (e.nativeEvent.isComposing) return;
        // Kept from the window's own keys: the field is gone by the time they'd hear the key, so
        // they'd take ⏎ for opening the selected session (the main window's mainKeys.ts).
        if (e.key === 'Enter') {
          e.preventDefault();
          e.stopPropagation();
          keep();
        } else if (e.key === 'Escape') {
          e.preventDefault();
          e.stopPropagation();
          finish(null);
        }
      }}
      onBlur={keep}
    />
  );
}

/** A session this one came from (`parent`, over the title) or that came of it (under the title,
 *  hanging from it): its status, its title and how long since it last moved. A click shows it, a
 *  right-click gives its menu. */
function KinRow({ kin, now, parent = false, onShow, onMenu }: { kin: Kin; now: number; parent?: boolean; onShow?: (lane: Lane, session: Session) => void; onMenu?: (lane: Lane, session: Session) => void }) {
  const t = kin.session;
  const phrase = parent ? originWord(kin.how) : cameWord(kin.how);
  return (
    <button
      type="button"
      className={parent ? 'ca-sessinsp-kin is-parent' : 'ca-sessinsp-kin'}
      title={`${phrase} ${t.title}, in ${kin.lane.callsign}: ${STATUS_WORD[t.status].toLowerCase()}. Click to show it, right-click for its menu.`}
      onClick={() => onShow?.(kin.lane, t)}
      onContextMenu={
        onMenu &&
        ((e) => {
          e.preventDefault();
          e.stopPropagation();
          onMenu(kin.lane, t);
        })
      }
    >
      {parent ? <span className="ca-sessinsp-kin-phrase">{phrase}</span> : <span className="ca-sessinsp-elbow" aria-hidden="true" />}
      <SessionGlyph s={t} size={11} />
      <span className="ca-sessinsp-kin-title">{t.title}</span>
      {kin.how !== 'started' && !parent && <Icon name={kin.how === 'fork' ? 'git-fork' : kin.how === 'helper' ? 'subtask' : 'user'} size={11} />}
      <span className="ca-sessinsp-kin-age">{t.status === 'working' && t.statusSince ? duration(t.statusSince, now) : ago(t.lastActivity, now)}</span>
    </button>
  );
}

/** What keeps a line of what came of a session apart from the others. */
const cameKey = (line: CameLine) => (line.kind === 'kin' ? line.kin.session.key : line.kind === 'side' ? `side:${line.side.id}` : line.kind === 'starting' ? `starting:${line.starting.at}` : 'runs');

/** The headless runs a session's commands started, on one line under its title: the glyph of
 *  the latest, or the working one while any works, how many, and how long since the latest moved.
 *  A click shows the latest, listed under the session in Sessions; the session's row counts the
 *  rest on its chip, whose double-click lists them all. */
function RunsRow({ runs, now, onShow }: { runs: Kin[]; now: number; onShow?: (lane: Lane, session: Session) => void }) {
  const latest = runs[0];
  const working = runs.filter((k) => k.session.status === 'working').length;
  const t = latest.session;
  const what = runs.length === 1 ? 'A headless run' : `${runs.length} headless runs`;
  return (
    <button
      type="button"
      className="ca-sessinsp-kin is-runs"
      title={`${what} its commands started (claude -p, codex exec)${working > 0 ? `, ${working} at work` : ''}: what ran them reads what they say. Click to show the latest, “${t.title}”, under this session in Sessions.`}
      onClick={() => onShow?.(latest.lane, t)}
    >
      <span className="ca-sessinsp-elbow" aria-hidden="true" />
      <SessionGlyph s={working > 0 ? { status: 'working' } : t} size={11} />
      <span className="ca-sessinsp-kin-title">{runs.length === 1 ? '1 headless run' : `${runs.length} headless runs`}</span>
      <Icon name="robot" size={11} />
      <span className="ca-sessinsp-kin-age">{ago(t.lastActivity, now)}</span>
    </button>
  );
}

/** A start the session's agent asked for whose session isn't here yet (`Board.starting`), under
 *  its title as what came of it: titled by how its prompt opens, starting, or once it's gone a few
 *  minutes without its session, waiting in its terminal on what that shows. A click opens its
 *  panel (`StartingPanel.tsx`) to answer its prompt, show its tab or mark it done. */
function StartingRow({ starting: s, now, onShow, onMenu }: { starting: Starting; now: number; onShow?: (starting: Starting) => void; onMenu?: (starting: Starting) => void }) {
  const who = `${s.harness} on ${s.account}`;
  const where = s.terminal ? `in ${s.terminal}, in ${s.place}` : `in ${s.place}`;
  const state = startingState(s);
  const said = s.stuck
    ? s.screen
      ? `${who} hasn't made its session ${duration(s.at, now)} after it was started ${where}: its terminal, which may be behind your windows, waits on this to be answered before it starts.\n\n${s.screen}`
      : `${who} hasn't made its session ${duration(s.at, now)} after it was started ${where}: its terminal, which may be behind your windows, may be waiting on a screen of its own before it starts.`
    : `${who} is starting ${where}. It shows here as its session once ${s.harness} makes one.`;
  const title = `${s.helper ? 'Its helper' : 'Started'}: ${startingTitle(s)}\n${said}${onShow ? '\n\nClick to show it.' : ''}`;
  return (
    <button
      type="button"
      className={cx('ca-sessinsp-kin', 'is-starting', s.stuck && 'is-stuck')}
      title={title}
      disabled={!onShow}
      onClick={() => onShow?.(s)}
      onContextMenu={
        onMenu &&
        ((e) => {
          e.preventDefault();
          e.stopPropagation();
          onMenu(s);
        })
      }
    >
      <span className="ca-sessinsp-elbow" aria-hidden="true" />
      <SessionGlyph s={{ status: s.stuck ? 'needs' : 'working' }} size={11} />
      <span className="ca-sessinsp-kin-title">{startingTitle(s)}</span>
      <span className="ca-sessinsp-kin-state">{state}</span>
      {s.helper && <Icon name="subtask" size={11} />}
      <span className="ca-sessinsp-kin-age">{duration(s.at, now)}</span>
    </button>
  );
}

/** A side conversation asked about the session (`Board.sides`), under its title as what came of
 *  it: answering or done, what it was first asked, and when it was last asked. A click shows it
 *  above the box (or brings its window forward, out in one). */
function SideKinRow({ sessionKey, side: g, now }: { sessionKey: string; side: SideGlance; now: number }) {
  const asked = g.asked === 1 ? '1 question' : `${g.asked} questions`;
  return (
    <button
      type="button"
      className="ca-sessinsp-kin is-side"
      title={`On the side: ${g.question}\n${asked}, ${g.running ? 'answering now' : 'answered'} by a throwaway copy of this conversation, which the session never saw. Click to show it above the box.`}
      onClick={() => showSide(sessionKey, g)}
    >
      <span className="ca-sessinsp-elbow" aria-hidden="true" />
      <SessionGlyph s={{ status: g.running ? 'working' : 'idle' }} size={11} />
      <span className="ca-sessinsp-kin-title">{sideTitle(g)}</span>
      <Icon name="help" size={11} />
      <span className="ca-sessinsp-kin-age">{ago(g.lastAt, now)}</span>
    </button>
  );
}

/** The PR an automatic review's session reviews (`Session.helper`), over its title where a
 *  helper's session names the one it works for (`KinRow`): a click opens the PR on GitHub. */
/** Over the title of an orchestrator's session (`Session.orchestrator`): what it keeps watch
 *  over, and when it last looked, or that it's off; a click shows its schedule. */
function OrchestratorOf({ o, now, onShow }: { o: NonNullable<Session['orchestrator']>; now: number; onShow?: (id: string) => void }) {
  const words = scopeWords(o.project);
  const when = o.paused ? 'off' : o.lookedAt ? `looked ${agoPhrase(o.lookedAt, now)}` : null;
  return (
    <button
      type="button"
      className="ca-sessinsp-kin is-parent is-orchestrator"
      title={`The orchestrator for ${words}: it keeps watch over ${o.project ? `${o.project}’s` : 'your projects’'} sessions for you and looks whenever something needs a look.${onShow ? ' Click to show its schedule.' : ''}`}
      disabled={!onShow}
      onClick={() => onShow?.(o.schedule)}
    >
      <span className="ca-sessinsp-kin-phrase">Orchestrator for</span>
      <Icon name="compass" size={11} />
      <span className="ca-sessinsp-kin-title">{words}</span>
      {when && <span className="ca-sessinsp-kin-age">{when}</span>}
    </button>
  );
}

/** Over the title of a session a schedule started or keeps going: which, a click away. */
function FromSchedule({ schedule, onShow }: { schedule: { id: string; name: string }; onShow?: (id: string) => void }) {
  return (
    <button type="button" className="ca-sessinsp-kin is-parent" title={`A run of the schedule “${schedule.name}”.${onShow ? ' Click to show it.' : ''}`} disabled={!onShow} onClick={() => onShow?.(schedule.id)}>
      <span className="ca-sessinsp-kin-phrase">From the schedule</span>
      <Icon name="calendar" size={11} />
      <span className="ca-sessinsp-kin-title">{schedule.name}</span>
    </button>
  );
}

function ReviewOf({ pr, yours, prs, onOpenPr }: { pr: string; yours: boolean; prs: Pr[]; onOpenPr?: (pr: Pr) => void }) {
  const [slug, number] = pr.split('#');
  // reviews.json keys a PR in lower case, as GitHub's names compare.
  const found = prs.find((p) => p.url.toLowerCase().includes(`github.com/${slug}/pull/${number}`));
  return (
    <button
      type="button"
      className="ca-sessinsp-kin is-parent"
      title={`An automatic review of #${number}: Codealong posts what it writes. ${yours ? 'You’re talking to it, so its turns are yours until its next round.' : 'Its turns don’t wait on you; it shows when it needs you, or once you write to it.'}${found && onOpenPr ? ' Click to open the PR.' : ''}`}
      disabled={!found || !onOpenPr}
      onClick={() => found && onOpenPr?.(found)}
    >
      <span className="ca-sessinsp-kin-phrase">Review of</span>
      <Icon name="pr" size={11} />
      <span className="ca-sessinsp-kin-title">{found ? `#${number} ${found.title}` : `#${number}`}</span>
    </button>
  );
}

/** What the session used and cost, its subagents' calls included, from the token ledger
 *  (ledger.rs), in its details: at API prices, and what was paid by the token where that's known.
 *  Another device's sessions are in that device's ledger, so they show none. */
function SessionCost({ sessionKey }: { sessionKey: string }) {
  const [spent, setSpent] = useState<SessionSpent | null>(null);
  useEffect(() => {
    let live = true;
    sessionTokens(sessionKey)
      .then((s) => live && setSpent(s))
      // A ledger that can't be read only leaves these lines out of the details.
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [sessionKey]);
  if (!spent || spent.total.calls === 0) return null;
  const t = spent.total;
  const byModel = spent.models.map((m) => `${m.key}: ${money(m.api)}, ${tokenCount(totalTokens(m.tokens))} tokens`).join('\n');
  return (
    <>
      <dt>Cost</dt>
      <dd title={byModel}>
        {money(t.api)} at API prices
        {t.paid > 0 ? ` · ${money(t.paid)} paid` : ''}
        {t.unpriced > 0 ? ' · some unpriced' : ''}
      </dd>
      <dt>Tokens</dt>
      <dd>
        {tokenCount(totalTokens(t.tokens))} · {Math.round(cacheShare(t.tokens) * 100)}% read from cache
      </dd>
    </>
  );
}

const sameName = (l: Label, name: string) => l.name.toLowerCase() === name.toLowerCase();

/** The labels you put on a session, each with a ✕ that takes it off, and with `adds`, a chip that
 *  puts one on or makes a new one (LabelPicker.tsx), where the window has the labels todos wear
 *  (`relabel`). A label goes by its name, since one on another device wears that Mac's: the ones
 *  it wears that this Mac has none of are offered too, to take off. A card short of room leaves
 *  adding to the session's menu (menus.ts `labelsMenu`). */
function SessionLabels({ session: s, relabel, adds }: { session: Session; relabel: SessionActions['relabel']; adds: boolean }) {
  const [picking, setPicking] = useState(false);
  const worn = s.labels ?? [];
  const wears = (l: Label) => worn.some((w) => sameName(w, l.name));
  const offered = relabel ? [...relabel.labels, ...worn.filter((w) => !relabel.labels.some((l) => sameName(l, w.name)))] : worn;
  const toggle = (id: string) => {
    const l = offered.find((x) => x.id === id);
    if (l) relabel?.run(wears(l) ? [] : [l], wears(l) ? [l.name] : []);
  };
  return (
    <>
      {worn.map((l) => (
        <LabelChip key={l.id} label={l} title={`Labelled ${l.name}: it stays until you take it off`} remove={relabel && (() => relabel.run([], [l.name]))} />
      ))}
      {relabel && adds && (
        <span className="ca-labelpick-anchor">
          <AddChip icon="tag" label={worn.length ? 'Label' : 'Add label'} title="Put a label on it, or make a new one" open={picking} onToggle={() => setPicking(!picking)} />
          {picking && (
            <LabelPicker
              labels={offered}
              chosen={offered.filter(wears).map((l) => l.id)}
              onToggle={toggle}
              // As its device will make it, in the next color not taken (todos.rs `named`).
              onCreate={(name) => relabel.run([{ id: newId('l'), name, color: nextColor([...relabel.labels]) }], [])}
              onClose={() => setPicking(false)}
            />
          )}
        </span>
      )}
    </>
  );
}

export function SessionHeader({ lane, session: s, apps, now, onOpen, onShowLane, prs = [], onShowPr, onOpenPr, onPrMenu, todos, onShowTodo, lineage, schedule, onShowSchedule, bot, botFace, onBotFace, onShowSession, onSessionMenu, onShowStarting, onStartingMenu, onMenu, onSeen, actions, seenAbove, onKeep, keepTitle, onPopOut, poppedOut, onClose, closeTitle, renaming, onRename, device, back, maximized, onMaximize, compact, accountBelow, inMain, onMove, accountLimit }: SessionHeaderProps) {
  const [details, setDetails] = useState(false);
  const [allPrs, setAllPrs] = useState(false);
  const [allTodos, setAllTodos] = useState(false);
  const [allKin, setAllKin] = useState(false);
  const [allArtifacts, setAllArtifacts] = useState(false);
  const [allTabs, setAllTabs] = useState(false);
  const [allTasks, setAllTasks] = useState(false);
  // Its place leads with its project's org avatar where the window says the project, in the
  // folder's stead, as a worktree's chip does: the two side by side said the same thing twice.
  const avatar = useProjectAvatar(lane.project);
  const placeIcon = <ProjectIcon src={avatar} size={12} fallback />;
  const artifacts = s.artifacts ?? [];
  const browserTabs = s.browserTabs ?? [];
  const tasksShown = allTasks && (s.tasks?.length ?? 0) > 0;
  // The latest started first: it's the one shown, and the rest open under it in the order they
  // started, so the list holds still as they work.
  const came = useMemo(() => cameLines(lineage), [lineage]);
  const listed = useMemo(() => panelTodos(todos ?? []), [todos]);
  // The todo it's on: one in progress, else one still to do. Done and archived ones wait behind
  // "+N", or a count that says what they are.
  const current = listed.find(isOpen);

  const icons = useEditorIcons(apps);
  // Shown in the panel it lives in, it has nowhere of its own to open.
  const shownHere = !!inMain && !!s.hosted;
  const own = lane.targets.filter((t) => t.id.startsWith(`s|${s.key}|`) && !(shownHere && t.id === s.openTarget));
  // Under the ways to open the session, its folder: a new terminal there (⌃`, in every window that
  // shows a session, but where ⌃` is the session's own terminal under its box), and its worktree's
  // in any editor installed here. A session past the few its worktree lists opens by its own
  // target alone.
  const place: Target = { id: s.openTarget, icon: 'arrow-up-right', label: s.hosted ? 'Show in main window' : `Open in ${sessionPlace(s, apps.terminal)}`, detail: null, kbd: null, disabled: false, group: 'session' };
  const terminal = { name: apps.terminal, key: s.key, folder: middleTruncate(tildePath(runFolder(lane, s)), 44), kbd: actions?.ownTerminal ? undefined : chordKeys(CHORDS.terminal ?? '') };
  const folder = opensInEditor(lane) ? folderTargets(apps, icons, terminal) : [];
  const targets = folder.length > 0 ? [...(own.length > 0 || shownHere ? own : [place]), ...folder] : own;
  // Your editor, which comes first of them, when it's shown where it lives.
  const leads = shownHere ? (folder.find((t) => t.id.startsWith('l|editor|'))?.id ?? null) : s.openTarget;
  // Its glyph beside the title says how it stands, so the line under it says only since when.
  const since = s.statusSince ? (s.status === 'working' ? `For ${duration(s.statusSince, now)}` : agoPhrase(s.statusSince, now)) : agoPhrase(s.lastActivity, now);
  const snoozed = s.snoozedUntil ? ` · snoozed until ${snoozedWords(s, now)}` : '';
  // A snooze until its usage limit lifts, or until its account has room again (out of credits, or
  // a limit that doesn't say when it lifts), beside what the banner says of the limit: the first
  // line of its Snooze menu, run from there (snooze.ts `suggestedIn`), so a window working through
  // what waits on you goes on to the next, as ⌃⌘8 does.
  const liftsAt = suggestedSnooze(s, now);
  const snoozeTillLifted = liftsAt && liftsAt.why !== 'reply' ? suggestedIn(actions?.snooze) : null;
  const quiet = s.quiet ? ' · quiet' : '';
  const agentSeen = s.agentSeen ? ' · seen by its agent' : '';
  const raised = s.raised ? ` · moved to the top${raisedBy(s.raised)}` : '';
  // Set aside, it says since when it has waited on its side conversation rather than on you.
  // Where the glyph shows something else (archived, listening), the line says the status too.
  const glyphSays = !archivedShows(s) && !(s.listening && hearingShows(s.status));
  const said = s.aside != null && setAside(s) ? `On the side · ${agoPhrase(s.aside, now)}` : glyphSays ? since.charAt(0).toUpperCase() + since.slice(1) : `${s.asks ? 'Asks you' : STATUS_WORD[s.status]} · ${since}`;
  const status = (s.stalledSince ? `Silent since ${agoPhrase(s.stalledSince, now)}` : said) + raised + snoozed + quiet + agentSeen;
  const naming = !!renaming && !!onRename;
  // A double-click on the name renames it as the window's Rename does (`actions.rename`, there
  // only where its harness keeps names).
  const rename = naming ? undefined : actions?.rename;
  // Seen where the window says how, else by the session's own action, when it has a turn to see.
  const seen = seenAbove ? undefined : onSeen ? (seenable(s) ? onSeen : undefined) : actions?.seen?.run;
  const branch = s.branch ?? lane.branch;
  // Main window, in the windows that show a session as a card: not for a session Codealong runs
  // here, whose Open button goes there already. One on another device has no Open button.
  const toMain = !inMain && !(s.hosted && !device) ? actions?.reveal : undefined;

  return (
    <header className="ca-sessinsp-head" onContextMenu={headerMenu(onMenu && (() => onMenu()))}>
      {back && <PanelBack back={back} />}
      {lineage?.from && <KinRow kin={lineage.from} now={now} parent onShow={onShowSession} onMenu={onSessionMenu} />}
      {!lineage?.from && s.helper?.pr && <ReviewOf pr={s.helper.pr} yours={!!s.helper.yours} prs={prs} onOpenPr={onOpenPr} />}
      {/* Another machine's schedule isn't in this one's Schedules view. */}
      {s.bot && <BotLine bot={s.bot} n={s.bot.n} current={!!s.bot.current} onShow={onBotFace && (() => onBotFace('bot'))} />}
      {s.orchestrator && <OrchestratorOf o={s.orchestrator} now={now} onShow={device ? undefined : onShowSchedule} />}
      {!s.orchestrator && !s.bot && !lineage?.from && !s.helper?.pr && schedule && <FromSchedule schedule={schedule} onShow={onShowSchedule} />}
      <div className="ca-sessinsp-top">
        <SessionGlyph s={s} size={14} />
        <SessionEmblem emblem={s.emblem} of={s.key} size={20} />
        {naming ? (
          <NameField title={s.title} onDone={onRename} />
        ) : (
          <h3 className="ca-sessinsp-title" title={rename ? `${s.title}\nDouble-click to rename it` : s.title} onDoubleClick={rename && (() => rename.run())}>
            {s.title}
          </h3>
        )}
        <div className="ca-sessinsp-tools">
          {device ? (
            <DeviceBadge device={device} now={now} full />
          ) : targets.length > 0 ? (
            <OpenInMenu targets={targets} defaultId={leads} onOpen={onOpen} size="sm" variant="secondary" />
          ) : shownHere ? null : (
            <Button size="sm" icon="arrow-up-right" onClick={() => onOpen(s.openTarget)}>
              {s.hosted ? 'Show in main window' : `Open in ${sessionPlace(s, apps.terminal)}`}
            </Button>
          )}
          {toMain && (
            <Button variant="ghost" size="sm" icon="layout-sidebar" aria-label={toMain.label} title={`${toMain.label}: Codealong’s window comes forward on this session`} className="ca-sessinsp-tomain" onClick={toMain.run}>
              Main window
            </Button>
          )}
          {seen && <Button variant="ghost" size="sm" icon="check" aria-label="Mark as seen" title={keysIn('Mark as seen: it goes idle and leaves the bar (⌘E)')} className="ca-sessinsp-seen" onClick={seen} />}
          {onKeep && <Button variant="ghost" size="sm" icon="pin" aria-label="Keep on the desktop" title={keepTitle ?? 'Keep on the desktop: it stays up, here, until you close it. Dragging it by its header, or its edge to make it bigger, keeps it too.'} onClick={onKeep} />}
          {onPopOut && (
            <Button
              variant="ghost"
              size="sm"
              icon="picture-in-picture-on"
              aria-label={poppedOut ? 'Show its window' : 'Pop out'}
              aria-pressed={poppedOut}
              title={poppedOut ? 'Show its window: it’s open in a window of its own' : 'Pop out into a window of its own, which floats over your other apps until you close it'}
              className={poppedOut ? 'ca-sessinsp-popout is-on' : 'ca-sessinsp-popout'}
              onClick={onPopOut}
            />
          )}
          {onMaximize && (
            <Button
              variant="ghost"
              size="sm"
              icon={maximized ? 'minimize' : 'maximize'}
              aria-label={maximized ? 'Show the list' : 'Expand to the window'}
              aria-pressed={maximized}
              title={keysIn(maximized ? 'Show the list again (⇧⌘F)' : 'Expand to the whole window (⇧⌘F)')}
              className="ca-sessinsp-max"
              onClick={onMaximize}
            />
          )}
          {!compact && <Button variant="ghost" size="sm" icon="info-circle" aria-label="Details" aria-expanded={details} title={details ? 'Hide the details' : 'Details: its account, ID, folder, times and what it cost'} className={details ? 'ca-sessinsp-detailsbtn is-on' : 'ca-sessinsp-detailsbtn'} onClick={() => setDetails(!details)} />}
          {onMenu && <Button variant="ghost" size="sm" icon="dots" aria-label="More" aria-haspopup="menu" title="Snooze, archive, pin, rename, fork, copy and more" onClick={(e) => onMenu(below(e.currentTarget))} />}
          {onClose && <Button variant="ghost" size="sm" icon="x" aria-label="Close" title={keysIn(closeTitle ?? 'Close: it leaves the desktop (⌘W)')} onClick={onClose} />}
        </div>
      </div>
      {came.length > 0 && (
        <div className="ca-sessinsp-kids" role="list" aria-label="What came of this session">
          {(allKin ? came : came.slice(0, 1)).map((line, i) => (
            <div key={cameKey(line)} className="ca-sessinsp-kid" role="listitem">
              {line.kind === 'kin' ? (
                <KinRow kin={line.kin} now={now} onShow={onShowSession} onMenu={onSessionMenu} />
              ) : line.kind === 'runs' ? (
                <RunsRow runs={line.runs} now={now} onShow={onShowSession} />
              ) : line.kind === 'starting' ? (
                <StartingRow starting={line.starting} now={now} onShow={onShowStarting} onMenu={onStartingMenu} />
              ) : (
                <SideKinRow sessionKey={s.key} side={line.side} now={now} />
              )}
              {i === 0 && came.length > 1 && (
                <button
                  type="button"
                  className="ca-sessinsp-kids-more"
                  aria-expanded={allKin}
                  title={allKin ? 'Show only the latest' : came.slice(1).map(cameLineWords).join('\n')}
                  onClick={() => setAllKin(!allKin)}
                >
                  {allKin ? 'fewer' : `+${came.length - 1} more`}
                </button>
              )}
            </div>
          ))}
        </div>
      )}
      <div className="ca-sessinsp-meta">
        {naming ? (
          <span>{keysIn('⏎ renames it · Esc keeps the old name')}</span>
        ) : (
          <>
            <span>{status}</span>
            <span aria-hidden="true">·</span>
            {onShowLane ? (
              <button type="button" className="ca-sessinsp-lane" title={`Show ${lane.callsign}: ${tildePath(lane.path)}`} onClick={() => onShowLane(lane)}>
                {placeIcon}
                <ProjectPrefix project={lane.project} beside={[lane.callsign]} withIcon={false} />
                <span>{lane.callsign}</span>
              </button>
            ) : (
              <span className="ca-sessinsp-lane is-plain" title={tildePath(lane.path)}>
                {placeIcon}
                <ProjectPrefix project={lane.project} beside={[lane.callsign]} withIcon={false} />
                <span>{lane.callsign}</span>
              </span>
            )}
            {branch && (
              <>
                <span aria-hidden="true">·</span>
                <BranchLabel branch={branch} />
              </>
            )}
            {!accountBelow && (
              <>
                <span aria-hidden="true">·</span>
                <AccountLabel session={s} />
              </>
            )}
          </>
        )}
      </div>
      {s.limit && s.status !== 'working' && (
        <div className="ca-sessinsp-limit" role="note">
          <Icon name="alert" size={12} />
          <span className="ca-sessinsp-limit-words" title={limitWords(s.account, s.limit, now, !!actions?.moveOn, true)}>
            {limitPhrase(s.limit, now)}
          </span>
          {snoozeTillLifted && liftsAt && (
            <Button size="sm" title={`${limitSnoozeTitle(liftsAt, s.limit, now)} (${chordSigns(AUTO_SNOOZE_CHORD)})`} onClick={() => snoozeTillLifted.run()}>
              {liftsAt.why === 'room' ? 'Snooze until it has room' : 'Snooze until it lifts'}
            </Button>
          )}
          {actions?.moveOn ? (
            <Button size="sm" title="Its conversation goes on under that account, told to carry on where it stopped; this one is closed and archived" onClick={() => actions.moveOn?.run()}>
              {actions.moveOn.label}
            </Button>
          ) : (
            onMove && <MoveButton onMove={onMove} />
          )}
        </div>
      )}
      {s.cutOff != null && s.status !== 'working' && (
        <div className="ca-sessinsp-limit" role="note">
          <Icon name="alert" size={12} />
          <span className="ca-sessinsp-limit-words" title={cutOffWords(!!actions?.carryOn)}>
            {endedPhrase(s, 'cut-off')}
          </span>
          {actions?.carryOn && (
            <Button
              size="sm"
              title={
                s.hosted
                  ? 'It’s sent a message saying its last turn was cut off, to carry on where it left off'
                  : 'It goes on where its account’s last session did, told to carry on the turn that was cut off'
              }
              onClick={() => actions.carryOn?.run()}
            >
              {actions.carryOn.label}
            </Button>
          )}
          {onMove && <MoveButton onMove={onMove} />}
        </div>
      )}
      {endedSignedOut(s) && (
        <div className="ca-sessinsp-limit" role="note">
          <Icon name="alert" size={12} />
          <span className="ca-sessinsp-limit-words" title={signedOutWords(s, !!actions?.signIn)}>
            {endedPhrase(s, 'signed-out')}
          </span>
          {actions?.signIn && (
            <Button size="sm" icon="terminal" title={`Opens a terminal that signs ${s.account} in`} onClick={() => actions.signIn?.run()}>
              {actions.signIn.label}
            </Button>
          )}
        </div>
      )}
      {endedOnApiError(s) && (
        <div className="ca-sessinsp-limit" role="note">
          <Icon name="alert" size={12} />
          <span className="ca-sessinsp-limit-words" title={apiErrorWords(s, !!actions?.tryAgain)}>
            {endedPhrase(s, 'api')}
          </span>
          {actions?.tryAgain && (
            <Button size="sm" title="It’s sent a message saying its last turn ended on an API error, to try again where it left off" onClick={() => actions.tryAgain?.run()}>
              {actions.tryAgain.label}
            </Button>
          )}
          {onMove && <MoveButton onMove={onMove} />}
        </div>
      )}
      {accountLimit && !s.limit && s.status !== 'working' && !s.archived && (
        <div className="ca-sessinsp-limit is-warn" role="note">
          <Icon name="alert" size={12} />
          <span className="ca-sessinsp-limit-words" title={accountLimitWords(accountLimit, now, !!onMove)}>
            {accountLimitPhrase(accountLimit, now)}
          </span>
          {actions?.snoozeUntil && accountLimitSnoozeable(accountLimit, now) && accountLimit.resetsAt != null && (
            <Button size="sm" title={accountLimitSnoozeTitle(accountLimit.resetsAt, now)} onClick={() => actions.snoozeUntil?.(accountLimit.resetsAt!)}>
              Snooze until it lifts
            </Button>
          )}
          {onMove && <MoveButton onMove={onMove} />}
        </div>
      )}
      {bot && s.bot?.current && onBotFace && <BotChips bot={bot} n={s.bot.n} now={now} face={botFace ?? 'conversation'} onFace={onBotFace} />}
      {/* Hidden when it has nothing to show (SessionHeader.css), Jev's chip included. */}
      <div className="ca-sessinsp-links">
        {(allPrs ? prs : prs.slice(0, CHIPS_SHOWN)).map((pr) => (
          <PrChipCard key={pr.url} pr={pr} onShow={onShowPr && (() => onShowPr(pr))} onOpen={onOpenPr && (() => onOpenPr(pr))} onMenu={onPrMenu && (() => onPrMenu(pr))} />
        ))}
        {!allPrs && prs.length > CHIPS_SHOWN && <MoreChips names={prs.slice(CHIPS_SHOWN).map((p) => `#${p.number} ${p.title}`)} onShow={() => setAllPrs(true)} />}
        {(allArtifacts ? artifacts : artifacts.slice(0, CHIPS_SHOWN)).map((a) => (
          <ArtifactChip key={a.url} artifact={a} now={now} />
        ))}
        {!allArtifacts && artifacts.length > CHIPS_SHOWN && <MoreChips names={artifacts.slice(CHIPS_SHOWN).map((a) => a.title)} onShow={() => setAllArtifacts(true)} />}
        {(allTabs ? browserTabs : browserTabs.slice(0, CHIPS_SHOWN)).map((t, i) => (
          <BrowserTabChip key={`${t.browser}:${t.tabId ?? t.url}:${i}`} tab={t} now={now} remote={!!device} onOpen={() => onOpen(tabTarget(s.key, t))} />
        ))}
        {!allTabs && browserTabs.length > CHIPS_SHOWN && <MoreChips names={browserTabs.slice(CHIPS_SHOWN).map(tabOverflowLine)} onShow={() => setAllTabs(true)} />}
        <BackgroundChip session={s} now={now} open={tasksShown} onToggle={() => setAllTasks(!tasksShown)} />
        <PreviewChip preview={lane.preview} now={now} onOpen={() => onOpen('l|preview')} />
        <InsightChips session={s} />
        <PeerTalkChips session={s} now={now} onShowSession={onShowSession} onSessionMenu={onSessionMenu} />
        <OtherOwnerChips session={s} prs={prs} todo={current} onShowSession={onShowSession} />
        <SessionLabels session={s} relabel={actions?.relabel} adds={!compact} />
        {!allTodos && current && (
          <button type="button" className="ca-sessinsp-todo" title={`${current.title || 'Untitled'} · ${TODO_WORD[current.status]}.${onShowTodo ? ' Show the todo.' : ''}`} onClick={() => onShowTodo?.(current)}>
            <TodoGlyph status={current.status} />
            <span>{current.title || 'Untitled'}</span>
            <TodoOwnerTag todo={current} sessionKey={s.key} />
          </button>
        )}
        {!allTodos && listed.length > (current ? 1 : 0) && (
          <button
            type="button"
            className="ca-linkbtn ca-sessinsp-more"
            title={listed
              .filter((t) => t !== current)
              .map((t) => `${t.title || 'Untitled'} · ${TODO_WORD[t.status]}${t.archivedAt ? ', archived' : ''}`)
              .join('\n')}
            onClick={() => setAllTodos(true)}
          >
            {current ? `+${listed.length - 1}` : `${listed.length} ${closedWord(listed)}${listed.length === 1 ? 'todo' : 'todos'}`}
          </button>
        )}
      </div>
      {tasksShown && <BackgroundList session={s} now={now} remote={!!device} />}
      {allTodos && (
        <div className="ca-insp-todos">
          {listed.map((t) => (
            <button key={t.id} type="button" className="ca-insp-todo" title="Show the todo" onClick={() => onShowTodo?.(t)}>
              <TodoGlyph status={t.status} />
              <span className="ca-insp-todo-title">{t.title || 'Untitled'}</span>
              <span className="ca-meta">{TODO_WORD[t.status]}</span>
            </button>
          ))}
        </div>
      )}
      {details && (
        <dl className="ca-kv">
          <dt>Account</dt>
          <dd>
            <HarnessChip session={s} withStatus={false} />
          </dd>
          {s.live && s.mode && (
            <>
              <dt>Mode</dt>
              <dd>
                <ModeLabel mode={s.mode} /> <span className="ca-meta">{s.mode.detail}</span>
              </dd>
            </>
          )}
          <dt>Folder</dt>
          <dd className="ca-code" title={lane.path}>
            {middleTruncate(tildePath(lane.path), 60)}
          </dd>
          <dt>ID</dt>
          <dd className="ca-code" title={s.id}>
            {s.id}
          </dd>
          {s.startedAt != null && (
            <>
              <dt>Started</dt>
              <dd title={absolute(s.startedAt)}>{agoPhrase(s.startedAt, now)}</dd>
            </>
          )}
          <dt>Last prompt</dt>
          <dd title={absolute(s.lastPromptAt)}>{agoPhrase(s.lastPromptAt, now)}</dd>
          {!device && <SessionCost sessionKey={s.key} />}
          {s.live && s.pid ? (
            <>
              <dt>Process</dt>
              <dd>pid {s.pid}</dd>
            </>
          ) : null}
          {s.resumeCommand && (
            <>
              <dt>Resume</dt>
              <dd className="ca-code" title={s.resumeCommand}>
                {s.resumeCommand}
              </dd>
            </>
          )}
        </dl>
      )}
    </header>
  );
}
