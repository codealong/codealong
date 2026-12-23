// A message in a session's conversation that's neither yours nor its agent's (SessionThread.tsx):
// one Codealong sent by itself, or another session's (its side conversation's among them). Each is
// a quiet card, a line at its head saying what it is and who it's from, the sender a link, and
// when (or, while its session holds it, that it's queued), until a click opens it to the whole
// message:
// - Codealong's line is what the message comes to in a few words (glance.rs, from the engine),
//   the PR and each helper it names a link; the whole is written for the agent: session keys,
//   commands to run, what not to do.
// - Another session's is its sender, FYI where it was sent as one, and as much of the message as
//   fits, as it reads laid out (asked 2026-12-04). One that says all it does on that line has
//   nothing to open.
// The prompt a session was started with, where Codealong or another session's agent wrote it
// (briefs.ts), is one too, though its harness records it as yours: who it's from, with the PR to
// review and its files, or the brief's first lines.
// While ⌘F finds something in the whole message it shows open, so the find can show it. Whether
// it does goes by the words the message shows as the find reads them (ThreadFind.tsx `wordsIn`),
// drawn since the card's first render (hidden or cut) and read in the render that brings the
// find's pattern, so the card opens before the find looks, which passes over what's hidden or cut.

import { Fragment, useContext, useLayoutEffect, useRef, useState, type MouseEvent, type ReactNode } from 'react';
import type { Brief } from '../briefs';
import { absolute, ago } from '../format';
import { prRefOf } from '../prLinks';
import { showSide, showSides, sideForMessage, useKnownSides } from '../side';
import { shownText } from '../threadFind';
import type { Glance, GlanceAbout, GlanceNamed, GlancePart, GlancePr, TranscriptItem } from '../types';
import { says } from '../windowFind';
import { Markdown } from './Markdown';
import { Button, cx, Icon } from './primitives';
import { PrLink } from './PrLink';
import { ScheduleLink, SessionLink } from './SessionLink';
import { wordsIn } from './ThreadFind';
import { FindContext } from './WindowFind';

/** What a card shows closed: its line alone, or the message's first lines too (Codealong's, from
 *  an engine that gave it no line). */
type Closed = 'line' | 'start';

/** The card: `title` after `icon` at its head, then when (`at`) or `side` in its place, then the
 *  button that opens it where there's more to show; `children`, the whole message as the
 *  conversation draws it, under it. A `whole` line says all the message does, so it opens only
 *  where the card's width cuts it. `start` shows under the line while it's closed, in place of the
 *  message's own first lines. A right-click on its line is one on the message: its menu (Copy
 *  message), but on a link, which has its own. */
function MessageCard({ item, at, now, icon, says: iconSays, title, closed, whole = false, start, className, side, children }: { item: TranscriptItem; at: number; now: number; icon: string; says: string; title: ReactNode; closed: Closed; whole?: boolean; start?: ReactNode; className?: string; side?: ReactNode; children: ReactNode }) {
  const [opened, setOpened] = useState(false);
  const finding = useContext(FindContext);
  // Its first render, with nothing drawn yet, goes by its text.
  const body = useRef<HTMLDivElement>(null);
  const line = useRef<HTMLSpanElement>(null);
  const found = !!finding && says(finding, body.current ? wordsIn(body.current).text : shownText(item));
  const open = opened || found;
  // Whether there's more than it shows closed, measured while it's closed, as the panel's width
  // lays it out: first lines whose text is taller (as images in it come in), or a whole line
  // wider.
  const [long, setLong] = useState(false);
  useLayoutEffect(() => {
    const el = closed === 'start' ? body.current : whole ? line.current : null;
    if (!el || open) return;
    const measure = closed === 'start' ? () => setLong(el.scrollHeight > el.clientHeight + 1) : () => setLong(el.scrollWidth > el.clientWidth + 1);
    measure();
    const watch = new ResizeObserver(measure);
    watch.observe(el);
    if (closed === 'start' && el.firstElementChild) watch.observe(el.firstElementChild);
    return () => watch.disconnect();
  }, [closed, whole, open, item.text]);
  // A whole line is plain words, and what the message links to (a page, a file, a session) works
  // only in the message itself, so a card whose message has a link opens to it.
  const [links, setLinks] = useState(false);
  useLayoutEffect(() => {
    if (whole) setLinks(!!body.current?.querySelector('a, button'));
  }, [whole, item.text]);
  const opens = closed === 'line' ? !whole || long || links : long;
  const cut = closed === 'start' && !open;
  // A click anywhere on the line opens it, but on its links, which go where they say, and while
  // the find holds it open, which a click would leave open once the find closes.
  const toggle = (e: MouseEvent) => {
    if (!opens || found || (e.target as Element).closest('a, button')) return;
    setOpened(!opened);
  };
  // The message's own handler builds its menu (SessionThread.tsx `Said`), hidden or cut as it is.
  const menu = (e: MouseEvent) => {
    const said = body.current?.querySelector(':scope > .ca-thread-said');
    if (e.defaultPrevented || !said) return;
    e.preventDefault();
    said.dispatchEvent(new window.MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: e.clientX, clientY: e.clientY }));
  };
  return (
    <div className={cx('ca-msgcard', className, open && 'is-open')}>
      <div className={cx('ca-msgcard-head', opens && 'is-opens')} onClick={toggle} onContextMenu={menu}>
        <span className="ca-msgcard-icon" title={iconSays} role="img" aria-label={iconSays}>
          <Icon name={icon} size={13} />
        </span>
        <span ref={line} className="ca-msgcard-title">
          {title}
        </span>
        {side ??
          (at > 0 && (
            <span className="ca-meta" title={absolute(at)}>
              {ago(at, now)}
            </span>
          ))}
        {/* While the find is in it, it stays open: closing it would hide what the find shows. */}
        {opens && (
          <Button
            variant="ghost"
            size="sm"
            icon={open ? 'chevron-up' : 'chevron-down'}
            className="ca-msgcard-open"
            aria-expanded={open}
            aria-label={open ? 'Show less' : 'Show the whole message'}
            title={found ? 'It stays open while you find in it' : open ? 'Show less' : 'Show the whole message, as the session got it'}
            disabled={found}
            onClick={() => setOpened(!opened)}
          />
        )}
      </div>
      {start && !open && <div className="ca-msgcard-start">{start}</div>}
      <div ref={body} className={cx('ca-msgcard-body', cut && 'is-cut', cut && long && 'is-long')} hidden={closed === 'line' && !open}>
        {children}
      </div>
    </div>
  );
}

/** Each kind's icon, as the views draw a PR, a helper, a schedule, a review and carrying on. */
const ICON: Record<GlanceAbout, string> = { pr: 'pr', helper: 'robot', schedule: 'calendar', review: 'eye', 'carry-on': 'player-play', other: 'message' };

/** What Codealong sent by itself: what it comes to in a line, where the engine said (glance.rs),
 *  which opens to the whole; one an older engine sent, without that line, by its first lines. */
export function CodealongCard({ item, at, glance: g, now, side, children }: { item: TranscriptItem; at: number; glance?: Glance; now: number; side?: ReactNode; children: ReactNode }) {
  return (
    <MessageCard item={item} at={at} now={now} icon={g ? (ICON[g.about] ?? ICON.other) : ICON.other} says="Codealong sent this by itself" title={g ? <GlanceLine glance={g} /> : 'Codealong'} closed={g ? 'line' : 'start'} side={side}>
      {children}
    </MessageCard>
  );
}

/** The prompt a session was started with that isn't yours (briefs.ts): Codealong's by the PR to
 *  review and the files it gave with it, another session's agent's by who it's from and its first
 *  lines. */
export function BriefCard({ item, brief, at, now, children }: { item: TranscriptItem; brief: Brief; at: number; now: number; children: ReactNode }) {
  if (brief.by === 'session')
    return (
      <MessageCard
        item={item}
        at={at}
        now={now}
        icon={ICON.helper}
        says="Another session started this one, and wrote this"
        title={
          <>
            Brief from <SessionLink name={brief.key} unknown={<span className="ca-msgcard-named">another session</span>} />
          </>
        }
        closed="start"
        className="is-brief"
      >
        {children}
      </MessageCard>
    );
  const { pr, files } = brief;
  return (
    <MessageCard
      item={item}
      at={at}
      now={now}
      icon={ICON.review}
      says="Codealong started this session, and wrote this"
      title="Codealong asked for a review"
      closed="line"
      className="is-brief"
      start={
        <>
          <p>
            {renderPrNode(pr, `#${pr.number}`)} {pr.title}
          </p>
          {files.length > 0 && <Markdown text={files.join(' ')} />}
        </>
      }
    >
      {children}
    </MessageCard>
  );
}

/** Shortens verbose PR and review event wording (including from older engines) to concise form. */
function concisePrPart(line: string): string {
  const conflictBase = /^Its branch now conflicts with (.+), its base$/.exec(line);
  if (conflictBase) return `conflicts with ${conflictBase[1]}`;
  if (line === 'Its branch now conflicts with its base' || line === 'conflicts with its base') return 'conflicts';
  if (line.startsWith('Its branch now ')) return line.slice('Its branch now '.length);
  if (line.startsWith('Its ')) return line.slice('Its '.length);
  if (line === 'It was closed without being merged') return 'closed';
  if (line.startsWith('It was ')) return line.slice('It was '.length);
  if (line === 'Changes were asked for' || line === 'changes asked for') return 'changes requested';
  if (line.endsWith(' asked for changes')) return `${line.slice(0, -' asked for changes'.length)} requested changes`;
  if (line.endsWith(' had a review dismissed')) return `${line.slice(0, -' had a review dismissed'.length)}'s review dismissed`;
  if (line.endsWith(' reviewed it, with a comment on a line')) return `${line.slice(0, -', with a comment on a line'.length)} · 1 comment`;
  const multiComment = /^(.+ reviewed it), with (\d+) comments on lines$/.exec(line);
  if (multiComment) return `${multiComment[1]} · ${multiComment[2]} comments`;
  return line;
}

/** Where `#number` sits in a PR card's first happening: in place of "it" (`whather approved #430`),
 *  after an action (`ana requested changes on #430`, `ana commented on src/a.ts in #430`), or
 *  ahead of a state (`#430 conflicts with main`, `#430 merged`). */
function placePr(line: string): { before: string; after: string } {
  if (line.endsWith(' approved it') || line.endsWith(' reviewed it')) {
    return { before: line.slice(0, -2), after: '' };
  }
  const reviewedDot = line.indexOf(' reviewed it · ');
  if (reviewedDot >= 0) {
    return { before: line.slice(0, reviewedDot + ' reviewed '.length), after: line.slice(reviewedDot + ' reviewed it'.length) };
  }
  const reviewedComma = line.indexOf(' reviewed it,');
  if (reviewedComma >= 0) {
    return { before: line.slice(0, reviewedComma + ' reviewed '.length), after: line.slice(reviewedComma + ' reviewed it'.length) };
  }
  if (line.endsWith(' requested changes') || line.endsWith(' asked for changes') || line.endsWith(' commented') || line.endsWith("'s review dismissed") || line.endsWith(' had a review dismissed')) {
    return { before: `${line} on `, after: '' };
  }
  if (line.includes(' commented on ')) {
    return { before: `${line} in `, after: '' };
  }
  if (line === 'changes requested' || line === 'changes asked for') {
    return { before: 'Changes requested on ', after: '' };
  }
  if (line === 'approved' || line === 'merged' || line === 'closed' || line === 'conflicts' || line.startsWith('conflicts with ') || line.startsWith('checks failed')) {
    return { before: '', after: ` ${line}` };
  }
  return { before: '', after: ` · ${line}` };
}

function renderPrNode(pr: GlancePr, label: string): ReactNode {
  const ref = pr.url ? prRefOf(pr.url) : null;
  return ref && pr.url ? (
    <PrLink url={pr.url} pr={ref} plain>
      {label}
    </PrLink>
  ) : (
    <span className="ca-msgcard-named" title={pr.title || undefined}>
      {label}
    </span>
  );
}

function renderScheduleNode(s: GlanceNamed): ReactNode {
  return (
    <ScheduleLink id={s.key} name={s.title} icon={false} unknown={<span className="ca-msgcard-named">{s.title}</span>}>
      {s.title}
    </ScheduleLink>
  );
}

function batchPrLabel(pr: GlancePr, all: GlancePr[]): string {
  const ambiguous = all.some((other) => other.number === pr.number && other.url !== pr.url);
  if (ambiguous && pr.url) {
    const ref = prRefOf(pr.url);
    if (ref) return `${ref.slug}#${pr.number}`;
  }
  return `#${pr.number}`;
}

function stripScheduleLead(line: string, title: string): string {
  if (!title) return line;
  if (line === title) return '';
  if (line.startsWith(`${title} · `)) return line.slice(title.length + 3);
  if (line.startsWith(`${title}: `)) return line.slice(title.length + 2);
  return line;
}

function stripPrLead(line: string, label: string): string {
  if (!label) return line;
  if (line === label) return '';
  if (line.startsWith(`${label} · `)) return line.slice(label.length + 3);
  if (line.startsWith(`${label} `)) return line.slice(label.length + 1);
  return line;
}

function isReviewBatchPart(p: GlancePart, all: GlancePr[]): boolean {
  if (!p.pr) return false;
  if (!p.line) return true;
  const label = batchPrLabel(p.pr, all);
  return p.line === label || p.line === `Review ${label}`;
}

function renderPart(p: GlancePart, batchPrs: GlancePr[], concisePr: boolean): ReactNode {
  if (p.schedule) {
    const tail = stripScheduleLead(p.line, p.schedule.title);
    return (
      <>
        {renderScheduleNode(p.schedule)}
        {tail && (
          <>
            {' · '}
            <span className="ca-msgcard-line">{tail}</span>
          </>
        )}
      </>
    );
  }
  if (p.pr) {
    const label = batchPrLabel(p.pr, batchPrs);
    const node = renderPrNode(p.pr, label);
    const text = concisePrPart(stripPrLead(p.line, label));
    return (
      <>
        {node}
        {text && (
          <>
            {' '}
            <span className="ca-msgcard-line">{text}</span>
          </>
        )}
      </>
    );
  }
  return (
    <>
      {p.session && (
        <>
          <SessionLink name={p.session.key} unknown={<span className="ca-msgcard-named">“{p.session.title}”</span>} />{' '}
        </>
      )}
      <span className="ca-msgcard-line">{concisePr ? concisePrPart(p.line) : p.line}</span>
    </>
  );
}

function legacySchedule(g: Glance): Glance {
  if (g.about !== 'schedule' || g.schedule || g.parts.length !== 1) return g;
  const line = g.parts[0].line;
  const ran = /^“(.+)” ran$/.exec(line);
  if (ran) return { ...g, schedule: { key: '', title: ran[1] }, parts: [] };
  const withWhy = /^“(.+)”: (.+)$/.exec(line);
  if (withWhy) return { ...g, schedule: { key: '', title: withWhy[1] }, parts: [{ line: withWhy[2] }] };
  return g;
}

/** A glance's words: when it's about a PR, `#number` (plain, so it doesn't double the card's own
 *  icon; hovering opens the PR's full card) woven into the first happening, then any further parts;
 *  when it's about a schedule, a clickable link to the schedule before its concise trigger;
 *  otherwise each part, any session, schedule, or PR it names a link before it. */
function GlanceLine({ glance }: { glance: Glance }) {
  const g = legacySchedule(glance);
  const batchPrs = g.parts.map((p) => p.pr).filter((p): p is GlancePr => !!p);
  if (g.about === 'review' && !g.pr && g.parts.length > 1 && batchPrs.length === g.parts.length && g.parts.every((p) => isReviewBatchPart(p, batchPrs))) {
    return (
      <>
        <span className="ca-msgcard-line">{batchPrs.length} reviews: </span>
        {batchPrs.map((pr, i) => (
          <Fragment key={i}>
            {i > 0 && ', '}
            {renderPrNode(pr, batchPrLabel(pr, batchPrs))}
          </Fragment>
        ))}
      </>
    );
  }

  const pr = g.pr;
  const prNode = pr && renderPrNode(pr, `#${pr.number}`);
  if (pr && prNode) {
    if (g.parts.length === 0) return <>{prNode}</>;
    if (!g.parts[0].session) {
      const { before, after } = placePr(concisePrPart(g.parts[0].line));
      const rest = g.parts.slice(1);
      return (
        <>
          {before && <span className="ca-msgcard-line">{before}</span>}
          {prNode}
          {after && <span className="ca-msgcard-line">{after}</span>}
          {rest.map((p, i) => (
            <Fragment key={i}>
              {' · '}
              {renderPart(p, batchPrs, true)}
            </Fragment>
          ))}
        </>
      );
    }
  }

  const schedNode = g.schedule && renderScheduleNode(g.schedule);
  const head = prNode ?? schedNode;
  const parts =
    g.schedule && g.parts.length > 0 && !g.parts[0].session && !g.parts[0].schedule && !g.parts[0].pr
      ? (() => {
          const tail = stripScheduleLead(g.parts[0].line, g.schedule.title);
          return tail ? [{ ...g.parts[0], line: tail }, ...g.parts.slice(1)] : g.parts.slice(1);
        })()
      : g.parts;
  return (
    <>
      {head}
      {head && parts.length > 0 && ' · '}
      {parts.map((p, i) => (
        <Fragment key={i}>
          {i > 0 && ' · '}
          {renderPart(p, batchPrs, false)}
        </Fragment>
      ))}
    </>
  );
}

/** Another session's message (its side conversation's among them), on one line: who it's from,
 *  FYI where it was sent as one, and as much of it as fits; `side` in place of when, for one its
 *  session still holds. */
export function PeerCard({ item, at, now, sessionKey, side, children }: { item: TranscriptItem; at: number; now: number; sessionKey?: string; side?: ReactNode; children: ReactNode }) {
  const said = peerLine(item.text);
  const title = (
    <>
      <PeerLabel item={item} sessionKey={sessionKey} at={at} />
      {item.fyi && (
        <span className="ca-tag ca-msgcard-fyi" title="Sent as an FYI: it doesn’t wait on an answer">
          FYI
        </span>
      )}
      <span className="ca-msgcard-said">{said}</span>
    </>
  );
  return (
    <MessageCard item={item} at={at} now={now} icon="message-circle" says="Another session sent this" title={title} closed="line" whole={said === item.text.trim()} side={side}>
      {children}
    </MessageCard>
  );
}

/** Another session's message on a line, as it reads laid out (threadFind.ts `plainOf`): its marks
 *  and its links' targets left out, its lines run together, and no longer than a line could show. */
export function peerLine(text: string): string {
  const line = shownText({ kind: 'peer', text, at: 0, failed: false, cursor: 0, n: 0 })
    .replace(/\s+/g, ' ')
    .trim();
  return line.length > LINE_MAX ? `${line.slice(0, LINE_MAX - 1)}…` : line;
}

/** Longer than any card's line shows. */
const LINE_MAX = 400;

/** Who another session's message is from, as its card says. */
export function peerLabel(it: TranscriptItem): string {
  return it.from ? `From “${it.from}”` : 'From another session';
}

/** Who sent a message that's neither yours nor its agent's; none for those, whose bubble or panel
 *  says whose they are. */
export function sentBy(it: TranscriptItem): string | undefined {
  if (it.kind === 'codealong') return 'Codealong';
  return it.kind === 'peer' ? peerLabel(it) : undefined;
}

/** Whether a message shows as a card: one of those, unless its session took it back, which shows
 *  whole, saying so. */
export const isCarded = (it: TranscriptItem): boolean => sentBy(it) !== undefined && !it.withdrawn;

/** Who another session's message is from, by the name it goes by: a link to its session where the
 *  message said which one sent it (SessionLink.tsx), or to the session's side conversation where it
 *  came from one (side.ts). One this window doesn't list is its name, as before. */
function PeerLabel({ item, sessionKey, at }: { item: TranscriptItem; sessionKey?: string; at: number }) {
  const name = <span className="ca-msgcard-named">{item.from || 'Another session'}</span>;
  if (item.fromKey) {
    return (
      <SessionLink name={item.fromKey} unknown={name}>
        {item.from || 'Another session'}
      </SessionLink>
    );
  }
  if (sessionKey && (item.fromSide || item.from === 'Side conversation')) {
    return <SidePeerLabel sessionKey={sessionKey} item={item} at={at} name={name} />;
  }
  return name;
}

/** Links `Side conversation` to the side conversation it came from (or the session's side
 *  conversations list for older messages without an id when more than one could match); `name`
 *  where it's neither. */
function SidePeerLabel({ sessionKey, item, at, name }: { sessionKey: string; item: TranscriptItem; at: number; name: ReactNode }) {
  const { open, kept } = useKnownSides(sessionKey);
  const target = sideForMessage(open, kept, item.fromSide ?? undefined, at);
  if (!target) return name;
  const title =
    target.kind === 'side'
      ? target.question
        ? `On the side: ${target.question}\nClick to show it above the box.`
        : 'Click to show this side conversation above the box.'
      : 'Click to show this session’s side conversations above the box.';
  return (
    <button
      type="button"
      className="ca-sidelink"
      title={title}
      onClick={(e) => {
        e.stopPropagation();
        if (target.kind === 'side') showSide(sessionKey, target);
        else showSides(sessionKey, { kind: 'list' });
      }}
    >
      {item.from || 'Side conversation'}
    </button>
  );
}
