// A bot as the windows show it (bots.ts): its work, in its settings (`BotWork`: the schedules that
// wake it, the dashboards it keeps, its notes, its sessions, the one it keeps going and those before
// it, each with why it was taken over from, and what came of what was sent to it lately); its face
// ahead of its name over its session, which opens them (`BotMark`), and a chip in its header for each
// dashboard it keeps (`KeptChips`); and its panel while it has no session, a session's panel with
// nothing said yet, whose box starts its session (`BotPanel`).

import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ClipboardEvent, type RefObject } from 'react';
import { editFile, fileText, revealFile, showMain } from '../api';
import { filesToAttach, keepFiles, useFileDrop } from '../attachInput';
import { awayHint, awayOf, type Away } from '../away';
import { closeBotDialog } from '../botDialog';
import { botActions, botHandle, botPicked, botPlaces, BOT_PREFIX, type BoxPicks, endedWords, NO_PICKS, noSessionWords, picksMade, picksSaved, picksShown, placeFor, sendToBot, setBot, triggersOf, wakeWords } from '../bots';
import { onDraftChange, readDraft, writeDraft } from '../drafts';
import { keysIn } from '../platform';
import { useLatest } from '../latest';
import { mergeAttachments, splitAttachments, withAttachments } from '../todos';
import { enterEndsTalk } from '../talk';
import { absolute, ago, agoPhrase, resetsPhrase, tildePath } from '../format';
import { errorText, type Report } from '../report';
import { botAddress } from '../botConversation';
import { replyUnavailable } from '../devices';
import { scopeWords } from '../orchestrators';
import { OUTCOME_ICON, OUTCOME_WORD, whenIcon } from '../schedules';
import { AUTO, isAuto } from '../start';
import { useAutoGroupIn, useStartAccounts, useStartGroups } from '../startAccounts';
import type { Attachment, Bot, BotItem, DeviceView, DashKept, Emblem, Lane, Pr, ScheduleItem, Session, SessionBot, Usage } from '../types';
import { AgentMenu } from './AgentMenu';
import { AwayFoot } from './AwayBox';
import { AwayLine } from './AwayLine';
import { DeviceBadge } from './DeviceBadge';
import { AttachmentStrip } from './DescriptionEditor';
import { BoxMenu } from './ModelMenu';
import { BoxText, Chip, headerMenu, Icon, SessionEmblem, SessionGlyph, cx } from './primitives';
import { QueueStrip, type Hotkeys, type Queue } from './SessionPanel';
import { VoiceButtons } from './SessionReply';
import { placeIcon } from './StartControls';
import { SessionLink } from './SessionLink';
import { BotAskOver } from './BotAsk';
import { ArchivedBotPanel } from './BotArchive';
import { BotConversation, BotStatus } from './BotConversation';
import { SessionFilesHost } from './filePreview/SessionFiles';
import { PrChipCard } from './PrLink';

/** The first lines of a bot's notes, read again when it writes them. */
function useNotes(path: string, at: number | undefined): string | null {
  const [text, setText] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    fileText(path, false).then(
      (r) => live && setText(r.kind === 'text' ? r.text : null),
      // Notes not written yet, or a folder macOS hasn't let Codealong read: the path says where.
      () => live && setText(null),
    );
    return () => {
      live = false;
    };
  }, [path, at]);
  return text;
}

/** How many of the notes' lines show before Open. */
const NOTES_LINES = 12;

export interface BotWorkProps {
  bot: BotItem;
  /** The schedules, as the Schedules view has them, for the ones that wake it. */
  schedules: readonly ScheduleItem[] | undefined;
  now: number;
  onShowSchedule?: (id: string) => void;
  /** Pausing them all, under Woken by (its settings). */
  pause?: BotPause;
}

/** A section's heading, with what's done to it at its end. */
function Head({ label, action, onAction }: { label: string; action?: string; onAction?: () => void }) {
  return (
    <h4 className="ca-label ca-botface-head">
      <span>{label}</span>
      {action && onAction && (
        <button type="button" className="ca-linkbtn ca-botface-act" onClick={onAction}>
          {action}
        </button>
      )}
    </h4>
  );
}

/** Pausing what wakes a bot, where it's offered under Woken by (its settings): `paused` as it
 *  would be saved, `saved` while that's what the bot has. */
export interface BotPause {
  paused: boolean;
  saved: boolean;
  onPause: (paused: boolean) => void;
}

/** Shows a dashboard a bot keeps in the main window's Dashboards view, its settings put away. */
function showKept(d: DashKept): void {
  closeBotDialog();
  void showMain({ kind: 'dashboard', id: d.id, project: d.project });
}

/** What a bot does, past how it's set up: the schedules that wake it (a click shows one), and
 *  with `pause` the way to pause them all; the dashboards it keeps (a click shows one); the start
 *  of its notes; its sessions, now and before; and what came of what was sent to it lately: its
 *  settings, under Its work (BotDialog.tsx). */
export function BotWork({ bot, schedules, now, onShowSchedule, pause }: BotWorkProps) {
  const notes = useNotes(bot.notes, bot.notesAt);
  // The ones that go on running first, then the finished (a one-off that ran, spent times).
  const triggers = triggersOf(bot, schedules).sort((a, b) => Number(a.finished != null) - Number(b.finished != null));
  const kept = bot.dashboards ?? [];
  const shown = notes?.split('\n').slice(0, NOTES_LINES).join('\n').trimEnd();
  return (
    <>
      <section className="ca-insp-sec">
        <Head label="Woken by" action={pause && (pause.paused ? 'Resume its schedules' : 'Pause its schedules')} onAction={pause && (() => pause.onPause(!pause.paused))} />
        {pause?.paused && (
          <p className="ca-schedinsp-note">
            {pause.saved ? 'Its schedules are paused: each run is skipped.' : 'Its schedules are paused once you save: each run is skipped.'} What you and other sessions write, its helpers’ reports and Run now still reach it.
          </p>
        )}
        {pause && !pause.paused && !pause.saved && <p className="ca-schedinsp-note">Its schedules wake it again once you save.</p>}
        {triggers.length === 0 && <p className="ca-schedinsp-note">Nothing wakes it yet: a schedule can (Wakes a bot, in its dialog), and so does what you write to it.</p>}
        {triggers.map((s) => (
          <button key={s.id} type="button" className="ca-sessinsp-kin ca-botface-trigger" title={`${s.name}: ${s.whenWords}${onShowSchedule ? '. Click to show it in Schedules.' : ''}`} disabled={!onShowSchedule} onClick={() => onShowSchedule?.(s.id)}>
            <Icon name={s.finished != null ? 'check' : s.paused || pause?.paused ? 'player-pause' : whenIcon(s.when)} size={11} />
            <span className="ca-sessinsp-kin-title">{s.name}</span>
            <span className="ca-sessinsp-kin-age">{s.finished != null ? 'Finished' : s.whenWords}</span>
            {s.nextAt != null && s.finished == null && !s.paused && !pause?.paused && <span className="ca-sessinsp-kin-age">{resetsPhrase(s.nextAt, now)}</span>}
          </button>
        ))}
      </section>
      {kept.length > 0 && (
        <section className="ca-insp-sec">
          <Head label="Keeps" />
          {kept.map((d) => (
            <button key={d.id} type="button" className="ca-sessinsp-kin ca-botface-trigger" title={`${d.name}, in ${d.project}: it's asked to write a section again once it's out of date. Click to show it in Dashboards.`} onClick={() => showKept(d)}>
              <Icon name="layout-dashboard" size={11} />
              <span className="ca-sessinsp-kin-title">{d.name}</span>
              <span className="ca-sessinsp-kin-age">{d.project}</span>
            </button>
          ))}
        </section>
      )}
      <section className="ca-insp-sec">
        <Head label="Notes" action="Open" onAction={() => void editFile(bot.notes, null)} />
        <p className="ca-schedinsp-line" title={bot.notes}>
          {tildePath(bot.notes)}
          {bot.notesAt != null ? ` · written ${agoPhrase(bot.notesAt, now)}` : ' · none yet'}
        </p>
        {shown ? <pre className="ca-schedinsp-code ca-botface-notes">{shown}</pre> : null}
        {bot.notesAt != null && (
          <button type="button" className="ca-linkbtn ca-botface-reveal" onClick={() => void revealFile(bot.notes)}>
            Show in Finder
          </button>
        )}
      </section>
      <section className="ca-insp-sec">
        <Head label="Sessions" />
        <p className="ca-schedinsp-line">{bot.session ? `Session ${bot.n}${bot.since ? `, since ${agoPhrase(bot.since, now)}` : ''}` : bot.starting ? 'A session is starting for it.' : 'None now: what’s sent to it next starts one.'}</p>
        {bot.past.length > 0 && (
          <div className="ca-schedruns">
            {bot.past.map((p) => (
              <div key={p.key} className="ca-schedrun">
                <Icon name="archive" size={12} className="ca-schedrun-icon" />
                <div className="ca-schedrun-main">
                  <div className="ca-schedrun-line">
                    <b>Session {p.n}</b>
                    <span className="ca-schedrun-why">{endedWords(p)}</span>
                    <span className="ca-schedrun-at" title={`${absolute(p.from)} to ${absolute(p.to)}`}>
                      {agoPhrase(p.to, now)}
                    </span>
                  </div>
                  <span className="ca-schedrun-said">
                    <SessionLink name={p.key} unknown={<code>{p.key}</code>} />
                  </span>
                </div>
              </div>
            ))}
          </div>
        )}
      </section>
      {bot.runs.length > 0 && (
        <section className="ca-insp-sec">
          <Head label="Lately" />
          <div className="ca-schedruns">
            {bot.runs.slice(0, 8).map((r) => (
              <div key={`${r.at}-${r.why}`} className={cx('ca-schedrun', `is-${r.outcome}`)}>
                <Icon name={OUTCOME_ICON[r.outcome]} size={12} className="ca-schedrun-icon" />
                <div className="ca-schedrun-main">
                  <div className="ca-schedrun-line">
                    <b>{OUTCOME_WORD[r.outcome]}</b>
                    <span className="ca-schedrun-why">{r.why}</span>
                    <span className="ca-schedrun-at" title={absolute(r.at)}>
                      {ago(r.at, now)}
                    </span>
                  </div>
                  {r.said && <span className="ca-schedrun-said">{r.said}</span>}
                </div>
              </div>
            ))}
          </div>
        </section>
      )}
    </>
  );
}

/** A bot's mark ahead of its name, where a session has its status and its small emblem: its face on
 *  a round tile (a robot for one with none) with where it stands at its corner, as the sidebar and
 *  the desktop have it, so a bot reads as one before a word of it does (asked 2026-12-23). Its
 *  tooltip has its handle and which of its sessions this is, and a click opens its settings, where
 *  the window has them. */
export function BotMark({ bot, face, of, status, away = false, none = false, orchestrator, now, onOpen, does = 'open its settings' }: {
  bot: Pick<SessionBot, 'id' | 'slug' | 'name'> & Partial<Pick<SessionBot, 'n' | 'current'>>;
  face?: Emblem;
  /** Whose face it is, by its key: a linked machine's loads from there. */
  of: string;
  /** What stands at its corner; none for an archived bot's. */
  status?: Session;
  /** Its device can't be reached, so that's only how it was last seen. */
  away?: boolean;
  /** It has no session now: its panel stands in for one. */
  none?: boolean;
  orchestrator?: Session['orchestrator'];
  now: number;
  onOpen?: () => void;
  does?: string;
}) {
  const watches = orchestrator
    ? `, which keeps watch over ${scopeWords(orchestrator.project)}${orchestrator.paused ? ' (paused)' : orchestrator.lookedAt ? ` and looked ${agoPhrase(orchestrator.lookedAt, now)}` : ''}`
    : '';
  const which = none ? `The bot ${bot.name}, with no session now` : bot.current ? `Session ${bot.n ?? 0} of the bot ${bot.name}` : `An earlier session (${bot.n ?? 0}) of the bot ${bot.name}, which another has taken over from`;
  const title = `${botHandle(bot)}\n${which}${watches}.${onOpen ? ` Click to ${does}.` : ''}`;
  const drawn = (
    <>
      {face?.picture || face?.emoji ? <SessionEmblem emblem={face} of={of} size={26} /> : <Icon name="robot" size={22} />}
      {status && (
        <span className="ca-botmark-badge">
          <SessionGlyph s={status} size={11} still={away} />
        </span>
      )}
    </>
  );
  if (!onOpen) return <span className="ca-botmark" title={title}>{drawn}</span>;
  return (
    <button type="button" className="ca-botmark" title={title} aria-label={`${bot.name}’s settings`} onClick={onOpen}>
      {drawn}
    </button>
  );
}

/** A bot's chip, on a dashboard it keeps (DashboardsHost.tsx, showing its session or panel in
 *  Sessions) and on a PR it's with (PrBot.tsx): its face, or a robot, and its handle
 *  (`bot:security`). */
export function BotChip({ bot, face, title, does, onOpen }: { bot: Pick<SessionBot, 'id' | 'slug'>; face?: Emblem | null; title: string; does?: string; onOpen?: () => void }) {
  return (
    <Chip className="ca-botchip" title={title} act={onOpen} does={onOpen ? does : undefined}>
      {face?.picture || face?.emoji ? <SessionEmblem emblem={face} of={bot.id} size={14} /> : <Icon name="robot" size={12} />}
      <span>{botHandle(bot)}</span>
    </Chip>
  );
}

/** What the chip of a dashboard a bot keeps says: its name, and what it is, unless the name does. */
function keptWords(d: DashKept): string {
  return /dashboard/i.test(d.name) ? d.name : `${d.name} dashboard`;
}

/** The dashboards a bot keeps, a chip each, first of those in its session's header and its panel: a
 *  click shows one in Dashboards. None for a bot that keeps none, while dashboards are off, or on
 *  another machine, whose bots don't say what they keep. */
export function KeptChips({ bot }: { bot: BotItem | undefined }) {
  return (bot?.dashboards ?? []).map((d) => (
    <Chip key={d.id} className="ca-keptchip" title={`The dashboard ${d.name}, in ${d.project}, which this bot keeps up to date`} does="show it in Dashboards" act={() => showKept(d)}>
      <Icon name="layout-dashboard" size={12} />
      <span className="ca-keptchip-name">{keptWords(d)}</span>
    </Chip>
  ));
}

/** Persists a bot stand-in box's unsent text and attachments in `drafts.ts` under `draftKey`, so
 *  anything typed or attached during a session-takeover gap survives into the replacement session. */
function useBotDraft(draftKey: string, box: RefObject<HTMLTextAreaElement | null>) {
  const draftNow = useLatest(draftKey);
  const [draftInit] = useState(() => splitAttachments(readDraft(draftKey)));
  const [text, setTextNow] = useState(draftInit.text);
  const [attached, setAttachedNow] = useState<Attachment[]>(draftInit.attachments);
  const [sending, setSending] = useState(false);
  const sendingRef = useRef(false);
  const sentAttached = useRef<Attachment[]>([]);
  const textNow = useLatest(text);
  const attachedNow = useLatest(attached);
  const keepDraft = (t: string, a: Attachment[]) => {
    const unsent = sendingRef.current ? a.filter((x) => !sentAttached.current.some((w) => w.path === x.path)) : a;
    writeDraft(draftNow.current, withAttachments(sendingRef.current ? '' : t, unsent));
  };
  const setText = (t: string) => {
    setTextNow(t);
    keepDraft(t, attachedNow.current);
  };
  const setAttached = (next: Attachment[]) => {
    setAttachedNow(next);
    keepDraft(textNow.current, next);
  };
  const removeAttachment = (a: Attachment) => setAttached(attachedNow.current.filter((x) => x.path !== a.path));
  const mergeAttached = (added: Attachment[]) => setAttached(mergeAttachments(attachedNow.current, added));
  useEffect(
    () =>
      onDraftChange(draftKey, (raw, focus) => {
        const next = splitAttachments(raw);
        setTextNow(next.text);
        setAttachedNow(next.attachments);
        const el = box.current;
        if (!el) return;
        if (focus) el.focus();
        if (focus || document.activeElement === el) {
          window.requestAnimationFrame(() => el.setSelectionRange(next.text.length, next.text.length));
        }
      }),
    [draftKey, box],
  );
  const startSend = () => {
    const sentKey = draftKey;
    const sentText = textNow.current;
    const went = attachedNow.current;
    setSending(true);
    sendingRef.current = true;
    sentAttached.current = went;
    // Clear the stored draft while this send is in flight so a session landing meanwhile doesn't carry it over.
    writeDraft(sentKey, '');
    return {
      sent: () => {
        sendingRef.current = false;
        sentAttached.current = [];
        const same = draftNow.current === sentKey;
        const remaining = same ? attachedNow.current.filter((a) => !went.some((w) => w.path === a.path)) : [];
        if (same) {
          setTextNow('');
          setAttachedNow(remaining);
        }
        writeDraft(sentKey, withAttachments('', remaining));
        setSending(false);
      },
      failed: () => {
        sendingRef.current = false;
        sentAttached.current = [];
        const restore = draftNow.current === sentKey ? withAttachments(textNow.current, attachedNow.current) : withAttachments(sentText, went);
        writeDraft(sentKey, restore);
        setSending(false);
      },
    };
  };
  return { text, attached, sending, setText, removeAttachment, mergeAttached, startSend };
}

/** The box of a bot with no session, drawn as a session's box is (SessionReply.tsx): what's
 *  written, then where its sessions run and its `bot:` handle, and at the right the account,
 *  model and effort they start on (AgentMenu.tsx), with its usage, the microphone and Send, which
 *  starts its session. Where they run and on what are the bot's own settings, which each of its
 *  sessions starts from, so a pick here is saved to it (bots.ts `setBot`), as its settings would.
 *  A pasted or dropped screenshot or file waits in the strip over the words, as in a session's
 *  box, and goes with them as its reference (`images/…`), which the engine hands its session as
 *  it hands a session's. While nothing reaches the device it's on (`away`) it keeps what's written
 *  (AwayBox.tsx). */
function BotBox({ bot, device, away, usage, lanes, now, report, autoFocus }: { bot: BotItem; device?: DeviceView | null; away: Away | null; usage: Usage[]; lanes: Lane[]; now: number; report: Report; autoFocus?: boolean }) {
  const box = useRef<HTMLTextAreaElement>(null);
  const field = useRef<HTMLDivElement>(null);
  const { text, attached, sending, setText, removeAttachment, mergeAttached, startSend } = useBotDraft(`${BOT_PREFIX}${bot.id}`, box);
  useLayoutEffect(() => {
    const el = box.current;
    if (!autoFocus || !el) return;
    el.focus();
    el.setSelectionRange(el.value.length, el.value.length);
  }, [autoFocus]);
  // Files are kept before they go in, while you may go on writing: they join what's there then.
  const attach = (added: Attachment[]) => {
    mergeAttached(added);
    window.requestAnimationFrame(() => box.current?.focus());
  };
  useFileDrop(field, attach, (why) => report.error(why), !sending);
  const paste = (e: ClipboardEvent<HTMLTextAreaElement>) => {
    const files = filesToAttach(e);
    if (files.length === 0) return;
    e.preventDefault();
    keepFiles(files)
      .then(attach)
      .catch((err: unknown) => report.error(errorText(err)));
  };
  const message = withAttachments(text.trim(), attached);
  const accounts = useStartAccounts();
  const groups = useStartGroups();
  const autoGroup = useAutoGroupIn(bot.project ?? null);
  const auto = useMemo(() => ({ title: 'An account with room, picked again whenever a session of it starts.', groups, group: groups.find((g) => g.name === autoGroup) ?? null, lanes }), [groups, autoGroup, lanes]);
  // What was picked here that the board may not show yet (`picksShown`, `botPicked`).
  const [picks, setPicks] = useState<BoxPicks>(NO_PICKS);
  const picked = picksShown(picks, bot);
  const shown = { ...bot, ...picked };
  const [account, placeNow] = [shown.account, shown.place ?? null];
  const routing = useMemo(() => ({ groups, auto: autoGroup }), [groups, autoGroup]);
  const places = useMemo(() => botPlaces({ account, place: placeNow }, accounts, routing), [account, placeNow, accounts, routing]);
  const place = places.find((p) => p.id === (placeNow ?? '')) ?? places[0];
  const pick = (change: Partial<Bot>, said: string) => {
    void setBot(botPicked(bot, picked, change), said, report).then((at) => setPicks((p) => picksSaved(p, at)));
    setPicks((p) => picksMade(p, bot, change));
  };
  const send = () => {
    if (!message || sending || away) return;
    const inflight = startSend();
    sendToBot(bot, message).then(
      () => {
        inflight.sent();
        report.info(`Sent to ${bot.name}: a session starts for it.`);
      },
      (e: unknown) => {
        inflight.failed();
        report.error(errorText(e));
      },
    );
  };
  return (
    <div className="ca-composer ca-botbox">
      <div ref={field} className="ca-composer-field">
        {attached.length > 0 && <AttachmentStrip items={attached} onRemove={sending ? undefined : removeAttachment} />}
        <BoxText
          ref={box}
          className="ca-botbox-text"
          lines={8}
          value={text}
          hint={away ? awayHint(away, false) : `Write to ${bot.name} to start its session`}
          aria-label={`Write to ${bot.name}`}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key !== 'Enter' || e.shiftKey) return;
            // ⏎ ends talking into it first, as a session's box does (talk.ts `enterEndsTalk`).
            if (enterEndsTalk(e.currentTarget, e.nativeEvent.isComposing, (err) => report.error(errorText(err)))) return void e.preventDefault();
            if (e.nativeEvent.isComposing) return;
            e.preventDefault();
            send();
          }}
          onPaste={paste}
        />
        {away && <AwayFoot away={away} drafted={!!message} who={<span className="ca-boxplace ca-botbox-who">{botHandle(bot)}</span>} on={device && <DeviceBadge device={device} now={now} />} box={box} onFailed={(why) => report.error(why)} />}
        {!away && <div className="ca-composer-footrow">
          <div className="ca-composer-tools ca-composer-who">
            {!bot.id.startsWith('@') && <BoxMenu
              kind="place"
              sections={[{ key: 'places', options: places.map((p) => ({ id: p.id || OUT_OF_SIGHT, text: p.label, label: p.label, lead: <span className="ca-picker-check">{p.id === place.id ? <Icon name="check" size={14} /> : null}</span> })) }]}
              value={place.id || OUT_OF_SIGHT}
              icon={place.id ? placeIcon(place.id) : 'stack'}
              iconSize={12}
              label={place.label}
              title="Where its sessions run: a pick is saved to the bot, for each session it starts"
              placeholder="Runs in"
              onPick={(id) => {
                const to = places.find((p) => (p.id || OUT_OF_SIGHT) === id) ?? places[0];
                pick({ place: to.id || null }, `${bot.name}’s sessions run ${to.id ? `in ${to.label}` : 'out of sight'} now.`);
              }}
              onDone={() => box.current?.focus()}
            />}
            <span className="ca-boxplace ca-botbox-who">{botHandle(bot)}</span>
          </div>
          <div className="ca-composer-buttons">
            {!bot.id.startsWith('@') && <AgentMenu
              accounts={accounts}
              usage={usage}
              now={now}
              value={{ account: shown.account || AUTO, model: shown.model ?? null, effort: shown.effort ?? null }}
              auto={auto}
              title="Which account its sessions start on, on which model and at which effort: a pick is saved to the bot"
              disabled={accounts.length === 0}
              onPick={(p) => {
                const change = isAuto(p.account) ? { account: '', model: null, effort: null } : { account: p.account, model: p.model ?? null, effort: p.effort ?? null };
                // An account that can't start sessions where they run now runs them out of sight.
                const to = placeFor(change.account, placeNow, accounts, routing);
                const moved = to !== placeNow ? ', out of sight' : '';
                pick({ ...change, place: to }, `${bot.name}’s sessions start on ${change.account || 'Auto'}${change.model ? `, ${change.model}` : ''}${moved} now.`);
              }}
              onDone={() => box.current?.focus()}
            />}
            <VoiceButtons box={box} who={botAddress(bot.id)} onFailed={(why) => report.error(why)} />
            <button type="button" className="ca-composer-send" aria-label="Send" title={keysIn('Send (⏎): a session starts for it, from its standing prompt and notes')} disabled={!message || sending} onClick={send}>
              <Icon name="arrow-up" size={16} stroke={2} />
            </button>
          </div>
        </div>}
      </div>
    </div>
  );
}

/** Where a bot's sessions run when none is picked, as its place menu names it. */
const OUT_OF_SIGHT = 'out-of-sight';

export interface BotPanelProps {
  schedules?: ScheduleItem[];
  bot: BotItem;
  /** Its row's stand-in (bots.ts `standIn`), whose glyph its header wears, in its lane. */
  session: Session;
  lane: Lane;
  device?: DeviceView | null;
  now: number;
  /** The accounts' usage, for the chip its box says its account on, and the board's worktrees,
   *  which Auto's groups pick by. */
  usage: Usage[];
  lanes: Lane[];
  onEdit: () => void;
  /** Its menu, as its row's (bots.ts `botMenu`), at the header's … or a right-click on it. */
  onMenu?: (at?: { x: number; y: number }) => void;
  report: Report;
  queue?: Queue;
  hotkeys?: Hotkeys;
  /** Puts the cursor in the box. */
  autoFocus?: boolean;
  /** Open PRs from its helpers while the bot has no live session. */
  prs?: Pr[];
  onShowPr?: (pr: Pr) => void;
  onOpenPr?: (pr: Pr) => void;
  onPrMenu?: (pr: Pr) => void;
}

/** How many helper PR chips a stand-in bot's header shows before "+N", matching SessionHeader. */
const BOT_PR_CHIPS = 3;

/** A bot's panel while it has no session, as its session's would be: the head with its face, which
 *  opens its settings (where its standing prompt and its work are), its name and what's done to it,
 *  where it works and the dashboards it keeps under that, an empty conversation that says what
 *  wakes it next, and the box, which starts its session with what's written. */
export function BotPanel(props: BotPanelProps) {
  const { bot, lane, device } = props;
  return (
    // What it names opens as in its session's panel (SessionPanel.tsx), found by the bot itself.
    <SessionFilesHost sessionKey={botAddress(bot.id)} device={device} folder={bot.folder} worktree={lane.path} moved={bot.said ?? 0}>
      <NoSessionPanel {...props} />
    </SessionFilesHost>
  );
}

function NoSessionPanel({ bot, session, lane, device, schedules, now, usage, lanes, onEdit, onMenu, report, queue, hotkeys, autoFocus, prs = [], onShowPr, onOpenPr, onPrMenu }: BotPanelProps) {
  const [allPrs, setAllPrs] = useState(false);
  if (bot.archivedAt != null) return <ArchivedBotPanel bot={bot} archivedAt={bot.archivedAt} schedules={schedules} now={now} report={report} queue={queue} hotkeys={hotkeys} onMenu={onMenu} />;
  const acts = botActions(bot, report, onEdit);
  const said = noSessionWords(bot, now);
  const away = awayOf(device);
  const unavailable = away ? null : replyUnavailable(device, true);
  return (
    <aside className="ca-insp ca-sessinsp ca-botinsp" aria-label={`The bot ${bot.name}`}>
      <QueueStrip
        queue={queue}
        hotkeys={hotkeys}
        of="this bot"
        // Under its name, or on the line under that when its status is there.
        say={bot.status ? undefined : said}
        buttons={lane.device ? [] : [
          { label: acts.fresh.label, headIcon: 'player-play', inHead: 'main', title: 'Start a session for it now, from its standing prompt and notes', run: acts.fresh.run },
          { label: acts.pause.label, headIcon: bot.paused ? 'clock' : 'player-pause', title: bot.paused ? 'Let its schedules wake it again' : 'Its schedules are skipped until you resume them; what you and other sessions write still reaches it', run: acts.pause.run },
          { label: 'Edit', headIcon: 'pencil', title: 'Change its standing prompt, where it works and what it may do', run: onEdit },
        ]}
        head={{
          mark: <BotMark bot={bot} face={bot.face} of={bot.id} status={session} away={!!away} none now={now} onOpen={onEdit} does={lane.device ? 'view and edit its schedules' : undefined} />,
          name: (
            <h3 className="ca-sessinsp-title" title={bot.name}>
              {bot.name}
            </h3>
          ),
          under: bot.status && <BotStatus status={bot.status} now={now} />,
          onMenu: lane.device ? undefined : onMenu,
          menuTitle: 'Wake it, pause its schedules, or change it',
        }}
      />
      <header className="ca-sessinsp-head" onContextMenu={headerMenu(onMenu && (() => onMenu()))}>
        <div className="ca-sessinsp-meta">
          {device && <><span>{device.name}</span><span aria-hidden="true">·</span></>}
          {bot.status && <><span>{said}</span><span aria-hidden="true">·</span></>}
          <span className="ca-sessinsp-lane is-plain" title={tildePath(lane.path)}>
            {lane.project ? `${lane.project} / ${lane.callsign}` : lane.callsign}
          </span>
        </div>
        <div className="ca-sessinsp-links">
          <KeptChips bot={bot} />
          {(allPrs ? prs : prs.slice(0, BOT_PR_CHIPS)).map((pr) => (
            <PrChipCard key={pr.url} pr={pr} onShow={onShowPr && (() => onShowPr(pr))} onOpen={onOpenPr && (() => onOpenPr(pr))} onMenu={onPrMenu && (() => onPrMenu(pr))} />
          ))}
          {!allPrs && prs.length > BOT_PR_CHIPS && (
            <button type="button" className="ca-linkbtn ca-sessinsp-more" title={prs.slice(BOT_PR_CHIPS).map((p) => `#${p.number} ${p.title}`).join('\n')} onClick={() => setAllPrs(true)}>
              +{prs.length - BOT_PR_CHIPS}
            </button>
          )}
        </div>
      </header>
      {/* Its conversation lasts across its sessions, and shows while it has none. */}
      {bot.said != null ? (
        <BotConversation away={away} bot={bot} session={null} now={now} />
      ) : (
        <div className="ca-thread ca-botinsp-empty">
          <p className="ca-botinsp-said">{bot.starting ? 'Its session is starting.' : 'No session yet: what you write below starts one, from its standing prompt and notes.'}</p>
          {!bot.starting && <p className="ca-empty">{wakeWords(bot, now)}</p>}
          <AwayLine away={away} shown="page" now={now} />
        </div>
      )}
      {unavailable ? (
        <p className="ca-sessinsp-remote" role="status">{unavailable}</p>
      ) : (
        <>
          {!away && <BotAskOver bot={bot} now={now} />}
          <BotBox bot={bot} device={device} away={away} usage={usage} lanes={lanes} now={now} report={report} autoFocus={autoFocus} />
        </>
      )}
    </aside>
  );
}
