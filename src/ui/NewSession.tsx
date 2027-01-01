// New session (newSession.ts), in the main window's Sessions panel in place of the selected row's: a
// session's panel before there's a session. Its box is the reply box it will have, in its place, so
// that sending changes only what's at the left of the foot (asked 2026-12-31): a session's mode and
// place, and until there's one where it starts, picked in the quick panel's own menus (QuickBar.tsx,
// useStartBox.ts). Over it is who else you could write to: with nothing typed the bots you do and
// the todos ready to start, and once there's a prompt who could take it instead, as under the quick
// panel's box. It finds nothing and lists nothing that waits on you: the list beside it does.
//
// ⏎ sends and ⇧⏎ starts a new line, as in a session's box; ↑ goes up to the rows, ⏎ then doing the
// one it's on; the quick panel's keys open the box's menus while the cursor is in it. What's written
// is kept (drafts.ts) until it's sent, so closing the panel loses nothing. Once sent, what you wrote
// is the first of its conversation, starting, until the window shows the session in its place, or
// back in the box with why it couldn't.

import { useEffect, useMemo, useRef, useState, type ClipboardEvent, type KeyboardEvent, type ReactNode, type RefObject } from 'react';
import { type Aim } from '../aim';
import { keepStartPlace, type Reveal } from '../api';
import { filesToAttach, keepFiles, useFileDrop } from '../attachInput';
import { onDraftChange, readDraft, writeDraft } from '../drafts';
import { useLatest } from '../latest';
import { useVoice } from '../listening';
import type { NewSession, NewSessionShown, SentStart } from '../newSession';
import { held as modsHeld, keysIn } from '../platform';
import { ALL_PROJECTS, attachmentsNote, CHATS, primaryRunningWords, projectCounts, SEND_TO_PLACEHOLDER, startTitle, todosStayNote } from '../quick';
import { onMenuKey, onQuickBoxKey, type PickerKind } from '../quickKeys';
import { COMPOSE } from '../quickRows';
import { errorText, type Report } from '../report';
import { useStartOptions } from '../startAccounts';
import { keepPlaceFailed, startTitleWords, withChosen } from '../start';
import { startTodosOf } from '../startTodos';
import { enterEndsTalk } from '../talk';
import { mergeAttachments, splitAttachments, withAttachments } from '../todos';
import type { Attachment, Board, DevicesView, Lane, Session, StartOptions, StartPlace } from '../types';
import type { useNewSession } from '../useNewSession';
import { useStartBox, useStartSettings } from '../useStartBox';
import { AttachButton } from './AttachButton';
import { AttachmentStrip } from './DescriptionEditor';
import { incognitoFor } from './IncognitoBits';
import { useMenuRoom } from './ModelMenu';
import { PanelHead } from './PanelHead';
import { BoxText, cx, Icon } from './primitives';
import { ListScope, ProjectMenu, QuickBar } from './QuickBar';
import { TodoStrip } from './QuickBits';
import { SendingPrompt } from './QuickInput';
import { QuickSections, type RowsShown } from './QuickRows';
import { startSaid } from './QuickStart';
import { TalkButton } from './SendButton';
import { NotYetSaid, YourText } from './ThreadRows';
import { useNewSessionActs } from './useNewSessionActs';
import { useNewSessionRows } from './useNewSessionRows';
import { useNow } from './useNow';
import { useSettled } from './useQuickSize';
import { useRowAim } from './useRowAim';
import { useTallest } from './useTallest';
import { WorkingLine } from './Working';

interface NewSessionPanelProps {
  shown: NewSessionShown;
  /** The project the window is on, where it opened on none of its own. */
  project: string;
  board: Board | null;
  /** Your other machines, while the board says they're on, and their worktrees. */
  devices: DevicesView | null;
  deviceLanes: Lane[];
  /** Starts what the box is set to; how it goes is `shown`'s to say. */
  onStart: (start: SentStart) => void;
  /** Keeps what the box is set to as another view takes the panel's place. */
  onKeep: (ask: NewSession, error: string | null) => void;
  /** Shows a session, a bot or a todo in the window. */
  onShow: (reveal: Reveal) => void;
  onSessionMenu: (lane: Lane, session: Session) => void;
  onClose: () => void;
  report: Report;
}

/** New session in the main window (App.tsx), from what the window keeps of it (useNewSession.ts). */
export function NewSessionHost({ news, reveal, setView, devices, ...rest }: { news: ReturnType<typeof useNewSession>; reveal: { readonly current: (r: Reveal) => void }; setView: (view: string) => void } & Pick<NewSessionPanelProps, 'project' | 'board' | 'devices' | 'deviceLanes' | 'onSessionMenu' | 'report'>) {
  const { newShown: shown } = news;
  if (!shown) return null;
  const close = () => {
    news.setNewShown(null);
    if (shown.from) setView(shown.from);
  };
  return (
    <NewSessionPanel
      {...rest}
      key={shown.opened}
      shown={shown}
      devices={rest.board?.devices?.enabled ? devices : null}
      onStart={(start) => void news.sendNew(shown, start)}
      onKeep={(ask, error) => news.keepNew(shown, ask, error)}
      onShow={(r) => {
        // Who it shows can be the row it's over, which selecting again wouldn't leave.
        if (r.kind !== 'new') news.setNewShown(null);
        reveal.current(r);
      }}
      onClose={close}
    />
  );
}

const CLOSES = 'Close: nothing was started, and what you wrote is kept for the next new session';

function NewSessionPanel(props: NewSessionPanelProps) {
  const { sending } = props.shown;
  if (sending) return <Starting {...sending} />;
  return <NewSessionBox {...props} />;
}

/** What you wrote as the first of its conversation, on its way, until the window lists the session. */
function Starting({ written, account, at }: NonNullable<NewSessionShown['sending']>) {
  return (
    <aside className="ca-insp ca-sessinsp ca-newsess is-starting" aria-label="New session">
      <PanelHead name={<h3 className="ca-sessinsp-title">New session</h3>} of="this session" />
      <div className="ca-thread">
        {written.trim() && <NotYetSaid prompt="new" body={<YourText text={written} />} state="Sending…" />}
        <WorkingLine since={at} word={`Starting ${account}`} />
      </div>
      <div className="ca-composer">
        <div className="ca-composer-field">
          <BoxText value="" lines={1} readOnly hint="You can reply once it’s going" aria-label="Message to the new session" onChange={() => {}} />
          {/* As tall as the box was, and as the session's will be. */}
          <div className="ca-composer-footrow">
            <div className="ca-composer-tools ca-composer-who" />
            <div className="ca-composer-buttons">
              <span className="ca-modelmenu-said">
                <span className="ca-account-name">{account}</span>
              </span>
              <Send label="Send" title="You can reply once it’s going" disabled onClick={() => {}} />
            </div>
          </div>
        </div>
      </div>
    </aside>
  );
}

/** The box's round ↑, a reply box's. */
function Send({ label, title, disabled, onClick }: { label: string; title: string; disabled: boolean; onClick: () => void }) {
  return (
    // The keyboard stays in the box.
    <button type="button" className="ca-composer-send" aria-label={label} title={title} disabled={disabled} onMouseDown={(e) => e.preventDefault()} onClick={onClick}>
      <Icon name="arrow-up" size={16} stroke={2} />
    </button>
  );
}

/** The most lines the box grows to, as a session's does (SessionReply.tsx). */
const LINES = 8;

/** The box, a session's reply box: what's attached, the words or who's looked for to send them to
 *  (`sendTo`), and under them the todos it's for and its foot (`children`). */
function StartBox({ input, incognito, menuOver, text, sendTo, attached, setAttached, addAttachments, onWrite, setSendTo, setCaret, onInputKey, closeSendTo, setError, children }: { input: RefObject<HTMLTextAreaElement | null>; incognito: boolean; menuOver: boolean; text: string; sendTo: string | null; attached: Attachment[]; setAttached: (next: Attachment[]) => void; addAttachments: (added: Attachment[]) => void; onWrite: (text: string, caret: number) => void; setSendTo: (text: string) => void; setCaret: (at: number) => void; onInputKey: (e: KeyboardEvent<HTMLTextAreaElement>) => void; closeSendTo: () => void; setError: (e: string | null) => void; children: ReactNode }) {
  const inSendTo = sendTo !== null;
  const field = useRef<HTMLDivElement>(null);
  // The projects' menu opens from the head of the list, over the box as the box's own do.
  useMenuRoom(field, menuOver);
  const paste = (e: ClipboardEvent) => {
    const files = filesToAttach(e);
    if (files.length === 0) return;
    e.preventDefault();
    keepFiles(files)
      .then(addAttachments)
      .catch((err: unknown) => setError(errorText(err)));
  };
  return (
    <div className="ca-composer">
      <div
        ref={field}
        className={cx('ca-composer-field', incognito && 'ca-incognitobox ca-dark')}
        onMouseDown={(e) => {
          if ((e.target as Element).closest('button, textarea, .ca-picker')) return;
          e.preventDefault();
          input.current?.focus();
        }}
      >
        {attached.length > 0 && <AttachmentStrip items={attached} onRemove={(a) => setAttached(attached.filter((x) => x.path !== a.path))} />}
        <BoxText
          ref={input}
          value={sendTo ?? text}
          lines={LINES}
          hint={inSendTo ? SEND_TO_PLACEHOLDER : 'What should it do?'}
          spellCheck={!inSendTo}
          aria-label={inSendTo ? SEND_TO_PLACEHOLDER : 'First prompt for the new session'}
          onChange={(e) => (inSendTo ? setSendTo(e.target.value) : onWrite(e.target.value, e.target.selectionStart))}
          onSelect={(e) => !inSendTo && setCaret(e.currentTarget.selectionStart)}
          onKeyDown={onInputKey}
          onPaste={paste}
        />
        {inSendTo && <SendingPrompt text={text} onEdit={closeSendTo} />}
        {children}
      </div>
    </div>
  );
}

/** The words in the box and what's attached, kept as you write them: with a prompt it opened on, only
 *  once they're not that. */
function useWords({ ask, kept }: NewSessionShown) {
  const opensOn = ask.prompt ?? '';
  const [todos, setTodos] = useState<string[]>(ask.todos ?? []);
  const [initial] = useState(() => splitAttachments(readDraft(kept) || opensOn));
  const [text, setText] = useState(initial.text);
  const [attached, setAttached] = useState<Attachment[]>(initial.attachments);
  const written = withAttachments(text, attached);
  useEffect(() => writeDraft(kept, written === opensOn ? '' : written), [kept, written, opensOn]);
  // Words that came back (useNewSession.ts `backToNewSession`), or were written in another window's.
  useEffect(
    () =>
      onDraftChange(kept, (raw) => {
        const next = splitAttachments(raw || opensOn);
        setText(next.text);
        setAttached(next.attachments);
      }),
    [kept, opensOn],
  );
  const clear = () => {
    setText('');
    setAttached([]);
    // At once: the panel can be gone before the effect runs.
    writeDraft(kept, '');
  };
  return { text, setText, attached, setAttached, todos, setTodos, written, clear };
}

/** The box's menus: which is open, and whether the agent's ← → step where it runs. One closed gives
 *  the box the keyboard back, unless another opened meanwhile. */
function useBoxMenus(input: RefObject<HTMLTextAreaElement | null>) {
  const [picker, setPicker] = useState<PickerKind | null>(null);
  const [stepsPlace, setStepsPlace] = useState(false);
  const refocus = () => window.requestAnimationFrame(() => document.activeElement?.closest('.ca-picker') || input.current?.focus());
  const closePicker = () => {
    setPicker(null);
    refocus();
  };
  const togglePicker = (k: PickerKind) => {
    if (picker === k) refocus();
    setPicker((p) => (p === k ? null : k));
  };
  return { picker, setPicker, stepsPlace, setStepsPlace, refocus, closePicker, togglePicker };
}

function NewSessionBox({ shown, project, board, devices, deviceLanes, onStart, onKeep, onShow, onSessionMenu, onClose, report }: NewSessionPanelProps) {
  const { ask } = shown;
  const words = useWords(shown);
  const { text, setText, attached, setAttached, todos, setTodos, written } = words;
  const textNow = useLatest(text);
  const [caret, setCaret] = useState(text.length);
  const [sendTo, setSendTo] = useState<string | null>(null);
  const inSendTo = sendTo !== null;
  const [activeKey, setActiveKey] = useState<string | null>(null);
  const [error, setError] = useState(shown.error);
  // A start turned down at once can say why before this box has given way to its starting.
  useEffect(() => {
    if (shown.error) setError(shown.error);
  }, [shown.error]);
  const now = useNow(30_000);
  const voice = useVoice();
  const root = useRef<HTMLElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const aim = useRef<Aim | null>(null);

  // Read again as the engine says them, with what Make default has changed since.
  const read = useStartOptions();
  const [chosen, setChosen] = useState<{ of: StartOptions; options: StartOptions } | null>(null);
  const options = chosen && chosen.of === read ? chosen.options : read;

  const settings = useStartSettings(() => ask.project ?? project, ask);
  const { picks } = settings;
  const { incognito } = picks;
  const box = useStartBox({ settings, board, devices, options, shown: true, now, words: { text, textNow, setText, caret, setCaret, input, todos: todos.length }, setActiveKey, setError });
  const { current, projects, projectIcons, lane, inNewWorktree } = box;
  const forStart = useMemo(() => startTodosOf(board, todos), [board, todos]);
  const { forTodos, todo, held } = forStart;
  const rowsOver = useNewSessionRows({ board, devices, deviceLanes, box, text, textNow, setText, caret, setCaret, input, attached, todo: !!todo, sendTo, incognito, now, setActiveKey, setError });
  const { routing, sections, rows, stale, sendList, prompted, countOf, mentionActive } = rowsOver;

  // Another view takes the panel's place: it's as it was once that's left.
  const asked = useLatest<NewSession>({ project: settings.project, laneId: settings.laneId, device: settings.device, agent: picks.agent, effort: picks.effort, place: picks.place, newWorktree: picks.newWorktree, incognito, todos, prompt: ask.prompt });
  const keep = useLatest(() => onKeep(asked.current, error));
  useEffect(() => () => keep.current(), [keep]);

  const { picker, setPicker, stepsPlace, setStepsPlace, refocus, closePicker, togglePicker } = useBoxMenus(input);
  // It's opened to be written in, from the end of what's there.
  useEffect(() => {
    const el = input.current;
    el?.focus();
    el?.setSelectionRange(el.value.length, el.value.length);
  }, []);
  const addAttachments = (added: Attachment[]) => {
    setAttached((prev) => mergeAttachments(prev, added));
    refocus();
  };
  useFileDrop(root, addAttachments, setError);

  const openSendTo = () => {
    setSendTo('');
    setActiveKey(null);
    setPicker(null);
    refocus();
  };
  const closeSendTo = () => {
    setSendTo(null);
    setActiveKey(null);
    refocus();
  };
  const acts = useNewSessionActs({ box, picks, board, text, written, attach: (w) => withAttachments(w, attached), todos, clear: words.clear, asked, pickMention: rowsOver.pickMention, openSendTo, setError, onStart, onShow, report });
  const { ready } = acts;

  /* ---- What ⏎ and a click do ---- */

  const start = () => {
    if (ready && box.startLane) routing.noteDone({ kind: 'start', target: box.startLane.id, newWorktree: inNewWorktree }, 'start-row');
    acts.start();
  };
  // The rows are over the box, so the last of them is the next one up from it.
  const keys = [...rows.map((r) => r.key), ...(inSendTo ? [] : [COMPOSE])];
  // ⏎ is Start's but for a skill's or a bot's name being typed, a bot named, or one being looked for:
  // it does the first of those, as in the quick panel (quickRows.ts `leadingKey`).
  const leads = inSendTo || box.slash || mentionActive ? keys[0] : COMPOSE;
  const active = activeKey && keys.includes(activeKey) ? activeKey : (leads ?? COMPOSE);
  const activate = (key: string, alt: boolean) => {
    const row = rows.find((r) => r.key === key);
    if (!row) return inSendTo ? undefined : start();
    routing.noteRow(row, alt);
    acts.doRow(row, alt);
  };
  const move = (delta: number) => setActiveKey(keys[Math.max(0, Math.min(keys.length - 1, keys.indexOf(active) + delta))] ?? null);
  useEffect(() => {
    list.current?.querySelector('.ca-quick-row.is-active')?.scrollIntoView({ block: 'nearest' });
  }, [active]);
  // A pointer passing over the rows picks none: it's on its way to the box, whose ⏎ is Start's.
  const { clickRow, pointerAt } = useRowAim({ list, aim, opens: shown.opened, active, keys: [], setActiveKey, activate });

  /* ---- Keys ---- */

  const onInputKey = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    // ⏎ ends what's being said into the box first, to be read over (talk.ts).
    if (e.key === 'Enter' && enterEndsTalk(e.currentTarget, e.nativeEvent.isComposing, (err) => setError(errorText(err)))) return e.preventDefault();
    onQuickBoxKey(e, { hearingHere: null, listen: false, inSendTo, rows, active, recallable: null, recall: null, attached, setError, listenToIt: () => {}, activate, closeSendTo, move, pickSkill: box.pickSkill, pickMention: rowsOver.pickMention, answerSession: acts.showSession, answerIn: () => {}, start, recallAt: () => {} });
  };
  // The box's menus have the quick panel's keys while the cursor is in it, before the window's own.
  const onKeyDown = (e: KeyboardEvent) => {
    const handled = () => {
      e.preventDefault();
      e.stopPropagation();
    };
    if (e.defaultPrevented) return e.stopPropagation();
    if (e.key === 'Escape' && inSendTo) {
      closeSendTo();
      return handled();
    }
    if (!modsHeld(e, 'Cmd')) return;
    // ⌘F stays the window's: the row that finds another bot or session is the next one up.
    if (onMenuKey(e.key.toLowerCase(), { inSendTo, listen: false, repoNow: box.repoNow, macs: box.macs, places: box.places, picker, stepsPlace, setStepsPlace, togglePicker })) handled();
  };
  /* ---- The box's settings ---- */

  const pickProject = (name: string) => {
    box.toProject(name);
    setActiveKey(null);
    closePicker();
  };
  const toDevice = (to: string | null, laneTo: string | null = null) => {
    box.toMachine(to, laneTo);
    closePicker();
  };
  const keepPlace = (names: string[], place: StartPlace) => {
    if (names.length === 0) return;
    keepStartPlace(names, place)
      .then(() => read && setChosen({ of: read, options: withChosen(options ?? read, names, place) }))
      .catch((e: unknown) => setError(keepPlaceFailed(e)));
  };

  const said = startSaid(box.planFor(true), {
    codexProjects: box.startOptionsNow?.codexProjects,
    app: null,
    title: startTitle(forTodos.length, lane ? startTitleWords(lane, inNewWorktree) : null),
    incognito,
    named: rowsOver.resolvedMention?.bot.name ?? null,
    prompt: prompted,
    notes: [routing.alreadyOn, primaryRunningWords(held, forTodos.length), box.skillLeftOut, !!box.deviceNow && forTodos.length > 0 && todosStayNote(forTodos.length)],
    also: attached.length > 0 && attachmentsNote(attached.length),
  });
  const note = error ?? said.note;
  const counts = useMemo(() => (board ? projectCounts(board, [...projects.map((p) => p.name), CHATS, ALL_PROJECTS]) : {}), [board, projects]);
  const settled = useSettled(inSendTo ? `\n${sendTo}` : text, routing.routing);
  const suggestedGroup = useTallest<HTMLDivElement>(settled);
  const rowsShown: RowsShown = {
    active,
    numbered: null,
    now,
    bots: board?.bots,
    route: routing.route,
    lastRoute: routing.lastRoute,
    sendLikely: !!sendList?.rows.some((r) => r.p != null),
    describe: routing.describe,
    inWaiting: () => false,
    held: () => ({ onPointerDown: () => {}, dragOf: '', extraClass: '' }),
    click: clickRow,
    menu: (r) => r.kind === 'session' && onSessionMenu(r.lane, r.session),
  };

  const projectsMenu = <ProjectMenu look="reply" projects={projects} counts={counts} chatShortcut={board?.chatShortcut} current={current} onPick={pickProject} onClose={closePicker} />;
  return (
    <aside ref={root} className="ca-insp ca-sessinsp ca-newsess" aria-label="New session" onKeyDown={onKeyDown}>
      <PanelHead name={<h3 className="ca-sessinsp-title">New session</h3>} of="this session" onClose={onClose} closeTitle={CLOSES} />
      <div ref={list} className="ca-newsess-list" role="listbox" aria-label="Who else to write to, and what’s ready to start" onMouseMove={pointerAt}>
        <div className="ca-quick-content">
          {sections.length > 0 && <ListScope current={current} icons={projectIcons} open={picker === 'project'} onPick={() => togglePicker('project')} onAll={() => pickProject(ALL_PROJECTS)} />}
          <QuickSections
            sections={sections}
            rows={rowsShown}
            suggestedGroup={suggestedGroup}
            count={countOf}
            stale={(g) => (g === 'suggested' ? stale : [])}
            routing={routing.routing}
            asPrompt
            routeProblem={routing.routeProblem}
            foundNothing={false}
            archived={null}
            refocus={refocus}
            sendList={sendList}
            building={false}
          />
        </div>
      </div>
      {note && !inSendTo && (
        <p className={cx('ca-quick-said', !!error && 'is-error')} role={error ? 'alert' : 'status'}>
          {note}
        </p>
      )}
      <StartBox
        input={input}
        incognito={incognito}
        menuOver={picker === 'project'}
        text={text}
        sendTo={sendTo}
        attached={attached}
        setAttached={setAttached}
        addAttachments={addAttachments}
        onWrite={(t, at) => {
          setActiveKey(null);
          setText(t);
          setCaret(at);
          setError(null);
        }}
        setSendTo={(t) => {
          setActiveKey(null);
          setSendTo(t);
        }}
        setCaret={setCaret}
        onInputKey={onInputKey}
        closeSendTo={closeSendTo}
        setError={setError}
      >
        {todo && <TodoStrip {...forStart} todo={todo} showSession={acts.showSession} unlink={() => setTodos([])} />}
        {!inSendTo && (
          <QuickBar
            look="reply"
            lead={<AttachButton onAttached={addAttachments} onError={setError} />}
            {...box.bar}
            projectMenu={projectsMenu}
            pickProject={pickProject}
            listen={false}
            picker={picker}
            setPicker={setPicker}
            togglePicker={togglePicker}
            closePicker={closePicker}
            stepsPlace={stepsPlace}
            setStepsPlace={setStepsPlace}
            refocus={refocus}
            appStart={null}
            destinations={box.places}
            keepPlace={keepPlace}
            toDevice={toDevice}
            setError={setError}
            incognito={incognitoFor(picks, box.deviceInfo, false)}
            aside={(prompted || mentionActive) && active !== COMPOSE}
            endWords={voice.on ? 'mic' : ''}
            end={
              <>
                <TalkButton box={input} onFailed={setError} />
                <Send label={incognito ? 'Start incognito' : 'Start'} title={keysIn(`${said.tip}\n${active === COMPOSE ? '⏎ or ⌘⏎' : '⌘⏎'} starts it`)} disabled={!ready || !said.ready} onClick={start} />
              </>
            }
          />
        )}
        {picker === 'project' && projectsMenu}
      </StartBox>
    </aside>
  );
}
