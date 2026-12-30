// Icons, marks, status glyphs, emblems, formatted text snippets, and keycaps.

import type { AriaRole, CSSProperties } from 'react';
import { Fragment, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { imageUrl } from '../../api';
import { pictureFrom } from '../../teammates';
import { withTimes } from '../../format';
import { archivedShows, laneWaits, listedStatus, setAside, type SideStatus, waitingHelpersWords, waitingOnHelpers, waitsInBackground } from '../../lanes';
import { hearingShows } from '../../listening';
import { LOGO_LABEL } from '../../logo';
import { capsSaid } from '../../platform';
import { pieces } from '../../prFiles';
import type { Waits } from '../../queue';
import type { SaidLine } from '../../quick';
import type { Bay, Emblem, Lane, LogoStatus, PrState, Session, Status, Surface } from '../../types';
import { MARK_PATHS, MARK_VIEW_BOX } from '../brand';
import { ICONS } from '../icons';

export const cx = (...parts: (string | false | null | undefined)[]) => parts.filter(Boolean).join(' ');

type GlyphStatus = Status | 'listening';

export const STATUS_WORD: Record<GlyphStatus, string> = {
  listening: 'Listening',
  needs: 'Needs you',
  error: 'Error',
  working: 'Working',
  unread: 'Your turn',
  idle: 'Idle',
  stopped: 'Stopped',
};

export const BAY_WORD: Record<Bay, string> = {
  needs: 'Needs you',
  working: 'Working',
  unread: 'Your turn',
  review: 'In review',
  idle: 'Idle',
  merged: 'Merged',
};

export const PR_WORD: Record<PrState, string> = {
  draft: 'Draft',
  open: 'Open',
  approved: 'Approved',
  changes: 'Changes requested',
  merged: 'Merged',
  closed: 'Closed',
};

export const PR_ICON: Record<PrState, string> = {
  draft: 'pr-draft',
  open: 'pr',
  approved: 'pr',
  changes: 'pr',
  merged: 'merge',
  closed: 'pr-closed',
};

export const SURFACE_ICON: Record<Surface, string> = { cli: 'terminal', app: 'app' };

/** Text with `backtick` spans as inline code and {ago:}/{for:} tokens as live times. */
export function Rich({ text, now }: { text: string; now: number }) {
  const parts = text.split('`');
  return (
    <>
      {parts.map((p, i) =>
        i % 2 ? (
          <code key={i} className="ca-ic">
            {p}
          </code>
        ) : (
          <Fragment key={i}>{withTimes(p, now)}</Fragment>
        ),
      )}
    </>
  );
}

/** Text with the words a search found in it marked, `marks` being [start, end) pairs in order; or
 *  the part of it `from` one place `to` another, with what of them falls there. */
export function Marked({ text, marks, from, to }: { text: string; marks: [number, number][]; from?: number; to?: number }) {
  return <>{pieces(text, marks, from, to).map((p, i) => (p.hit ? <mark key={i}>{p.text}</mark> : p.text))}</>;
}

/** The line of what was said that a search found a session by (quick.ts `saidLine`), the words
 *  marked, and who said it when it was you. */
export function SaidText({ said, className }: { said: SaidLine; className?: string }) {
  return (
    <span className={cx('ca-said', className)}>
      {said.you ? 'You: ' : ''}
      <Marked text={said.text} marks={said.marks} />
    </span>
  );
}

export function Icon({ name, size = 16, stroke = 1.5, title, className }: { name: string; size?: number; stroke?: number; title?: string; className?: string }) {
  const paths = ICONS[name];
  if (!paths) return null;
  return (
    <svg
      className={cx('ca-icon', className)}
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={stroke}
      strokeLinecap="round"
      strokeLinejoin="round"
      role={title ? 'img' : undefined}
      aria-label={title}
      aria-hidden={title ? undefined : true}
      focusable="false"
    >
      {paths.map((d, i) => (
        <path key={i} d={d} />
      ))}
    </svg>
  );
}

/** The rounded C surrounding a commit node, shared with the native app icon. */
export function Mark({ size = 16, status = 'idle' }: { size?: number; status?: LogoStatus }) {
  return (
    <svg className="ca-mark" data-status={status} width={size} height={size} viewBox={MARK_VIEW_BOX} role="img" aria-label={`Codealong · ${LOGO_LABEL[status]}`} focusable="false">
      <path d={MARK_PATHS[0]} />
      <path className="ca-mark-node" d={MARK_PATHS[1]} />
    </svg>
  );
}

/** How long a picture on another machine that didn't load waits before it's asked for again, the
 *  last again and again: that machine may have been away. */
const EMBLEM_AGAIN_MS = [15_000, 60_000, 300_000];

/** A session's or a schedule's emblem (emblems.rs): the emoji Jev picked, or the picture an account
 *  drew, which loads from the machine the session is on (`of`, its key), a teammate's too. Its name is its tooltip; it says
 *  nothing a row doesn't, so a reader passes over it. Nothing when it has none, and a picture
 *  that doesn't load gives way to its emoji, when it has one, until it's asked for again. */
export function SessionEmblem({ emblem, of, size = 16 }: { emblem?: Emblem; of: string; size?: number }) {
  const from = pictureFrom(of);
  // The picture that didn't load, so a new one is tried, and how many times it was asked again.
  const [failed, setFailed] = useState<string | null>(null);
  const [again, setAgain] = useState(0);
  useEffect(() => {
    // One kept here that didn't load isn't coming.
    if (!failed || !from) return;
    const wait = window.setTimeout(() => {
      setAgain((n) => n + 1);
      setFailed(null);
    }, EMBLEM_AGAIN_MS[Math.min(again, EMBLEM_AGAIN_MS.length - 1)]);
    return () => window.clearTimeout(wait);
  }, [failed, from, again]);
  if (emblem?.picture && emblem.picture !== failed) {
    const picture = emblem.picture;
    return <img className="ca-emblem" src={imageUrl(picture, from, again)} width={size} height={size} alt="" title={emblem.name} draggable={false} onError={() => setFailed(picture)} />;
  }
  if (!emblem?.emoji) return null;
  // The emoji drawn to fill its square, on a line its own height, wherever it sits.
  const box: CSSProperties = { width: size, height: size, fontSize: Math.round(size * 0.86), lineHeight: 1 };
  return (
    <span className="ca-emblem" style={box} title={emblem.name} aria-hidden="true">
      {emblem.emoji}
    </span>
  );
}

/** What a kind of wait on you is drawn as where the kinds are listed (Settings › Queue): a session by its status's glyph, a PR waiting on your review by the PR icon in the
 *  amber of what needs you, and a PR ready to merge by the merge icon in green. */
export function WaitsGlyph({ waits }: { waits: Waits }) {
  if (waits === 'reviews') return <Icon name="pr" size={12} stroke={1.75} className="ca-glyph-review" />;
  if (waits === 'merges') return <Icon name="merge" size={12} stroke={1.75} className="ca-glyph-merge" />;
  // A todo: due by its day, or ready to start.
  if (waits === 'due') return <Icon name="calendar-due" size={12} stroke={1.75} className="ca-glyph-due" />;
  if (waits === 'ready') return <Icon name="list-check" size={12} stroke={1.75} className="ca-glyph-ready" />;
  return <StatusGlyph status={waits} title="" />;
}

/** A status's glyph. `waiting` draws a working one as a clock that stands still: its turn is
 *  over and it waits on a command it left running in the background (`waitsInBackground`).
 *  `still` draws a working one half full, as reduced motion does: it was when last heard of. */
export function StatusGlyph({ status, size = 12, title, waiting = false, still = false }: { status: GlyphStatus; size?: number; title?: string; waiting?: boolean; still?: boolean }) {
  if (waiting && status === 'working') {
    return (
      <svg className="ca-glyph ca-glyph--waiting" width={size} height={size} viewBox="0 0 12 12" role="img" aria-label={title ?? 'Waiting on a command in the background'}>
        <circle className="ca-g-clock" cx="6" cy="6" r="4.25" />
        <path className="ca-g-hands" d="M6 3.6V6l1.7 1.1" />
      </svg>
    );
  }
  return (
    <svg className={cx('ca-glyph', `ca-glyph--${status}`, still && 'is-still')} width={size} height={size} viewBox="0 0 12 12" role="img" aria-label={title ?? STATUS_WORD[status]}>
      {status === 'listening' && (
        <>
          <circle className="ca-g-hearing-ring" cx="6" cy="6" r="4.5" />
          <circle className="ca-g-hearing" cx="6" cy="6" r="2.5" />
        </>
      )}
      {status === 'needs' && <rect className="ca-g-attn" x="2.45" y="2.45" width="7.1" height="7.1" rx="1.1" transform="rotate(45 6 6)" />}
      {status === 'working' && (
        <>
          <circle className="ca-g-track" cx="6" cy="6" r="4.25" />
          <path className="ca-g-arc" d="M6 1.75a4.25 4.25 0 0 1 4.25 4.25" />
          <path className="ca-g-half" d="M6 1.75a4.25 4.25 0 0 1 0 8.5z" />
        </>
      )}
      {status === 'unread' && <circle className="ca-g-unread" cx="6" cy="6" r="4.25" />}
      {status === 'idle' && <circle className="ca-g-idle" cx="6" cy="6" r="4" />}
      {status === 'stopped' && <circle className="ca-g-stopped" cx="6" cy="6" r="4" />}
      {status === 'error' && (
        <>
          <circle className="ca-g-alert" cx="6" cy="6" r="5" />
          <path className="ca-g-x" d="M4.25 4.25l3.5 3.5M7.75 4.25l-3.5 3.5" />
        </>
      )}
    </svg>
  );
}

/** A session's status glyph, a clock while it waits on a command left running in the background
 *  or on its side conversation (set aside, lanes.ts `setAside`), a recording light while it's
 *  hearing a meeting (`Session.listening`, listening.ts `hearingShows`), and a box once it's
 *  archived (`archivedShows`), wherever the session shows; a check for the box where its row says
 *  it's Done rather than Archived (`done`, lanes.ts `isDone`). `still` where its device can't be
 *  reached (away.ts). */
export function SessionGlyph({ s, size = 12, title, done = false, still = false }: { s: Pick<Session, 'status' | 'background' | 'listening' | 'aside'> & Partial<Pick<Session, 'archived' | 'waitingHelpers' | 'snoozedUntil'>>; size?: number; title?: string; done?: boolean; still?: boolean }) {
  if (s.listening && hearingShows(s.status)) return <StatusGlyph status="listening" size={size} title={title === '' ? '' : undefined} />;
  if (archivedShows(s) && done) {
    // Done, not yet Archived (lanes.ts `isDone`), where a row in Done & Archived says so: Tabler's
    // circle-check (icons.ts), at half its size, for the box.
    return (
      <svg className="ca-glyph ca-glyph--done" width={size} height={size} viewBox="0 0 12 12" role="img" aria-label={title ?? 'Done'}>
        <path className="ca-g-done" d="M1.5 6a4.5 4.5 0 1 0 9 0a4.5 4.5 0 1 0 -9 0M4.5 6l1 1l2 -2" />
      </svg>
    );
  }
  if (archivedShows(s)) {
    // Tabler's archive icon (icons.ts), at half its size.
    return (
      <svg className="ca-glyph ca-glyph--archived" width={size} height={size} viewBox="0 0 12 12" role="img" aria-label={title ?? 'Archived'}>
        <path className="ca-g-archived" d="M1.5 3a1 1 0 0 1 1-1h7a1 1 0 0 1 0 2h-7a1 1 0 0 1-1-1M2.5 4v5a1 1 0 0 0 1 1h5a1 1 0 0 0 1-1v-5M5 6h2" />
      </svg>
    );
  }
  // Set aside or waiting on reporting helpers, it's drawn as it's listed: working, waiting.
  const aside = setAside(s);
  const helpers = waitingOnHelpers(s);
  const label = title ?? (aside ? 'Waiting on its side conversation' : helpers ? waitingHelpersWords(s.waitingHelpers!) : undefined);
  return <StatusGlyph status={listedStatus(s)} size={size} title={label} waiting={waitsInBackground(s) || aside || helpers} still={still} />;
}

const SIDE_WORD: Record<SideStatus, string> = { working: 'Answering', unread: 'Answered, and you haven’t seen it', idle: 'Answered' };

/** A side conversation's glyph (lanes.ts `sideStatus`): a speech bubble where a session has its
 *  round status, so what you asked on the side reads apart from the agents at work beside it. It
 *  has dots while its copy answers, is filled as a turn to see is until you've seen the answer, and
 *  is an outline after. The bubble is the `side` icon (icons.ts) at half its size; the dots are a
 *  drawing of their own over it, for their fade (glyphs.css). */
export function SideGlyph({ status, size = 12 }: { status: SideStatus; size?: number }) {
  return (
    <span className={cx('ca-glyph', 'ca-sideglyph', `is-${status}`)} style={{ width: size, height: size }} role="img" aria-label={SIDE_WORD[status]}>
      <svg width={size} height={size} viewBox="0 0 12 12">
        <path className="ca-g-bubble" d="M9 2a1.5 1.5 0 0 1 1.5 1.5v4a1.5 1.5 0 0 1-1.5 1.5h-2.5l-2.5 1.5v-1.5h-1a1.5 1.5 0 0 1-1.5-1.5v-4a1.5 1.5 0 0 1 1.5-1.5z" />
      </svg>
      {status === 'working' && (
        <svg className="ca-g-dots" width={size} height={size} viewBox="0 0 12 12">
          <path d="M3.9 5.5h.01M6 5.5h.01M8.1 5.5h.01" />
        </svg>
      )}
    </span>
  );
}

/** A lane's status box: its status glyph, or its PR icon in review and merged bays. */
export function LaneGlyph({ lane }: { lane: Lane }) {
  if ((lane.bay === 'review' || lane.bay === 'merged') && lane.pr) {
    return (
      <span className={cx('ca-lane-pricon', `ca-pr--${lane.pr.state}`)}>
        <Icon name={PR_ICON[lane.pr.state]} size={14} stroke={1.75} title={`#${lane.pr.number} ${PR_WORD[lane.pr.state]}`} />
      </span>
    );
  }
  return <StatusGlyph status={lane.glyph} waiting={laneWaits(lane)} />;
}

/** Words kept to one line: cut short with an ellipsis where they don't fit, and then all of them
 *  over that line while the pointer is on it (base.css `.ca-oneline`), growing up from it, or down
 *  with `down`, toward the room there is. The whole is drawn by CSS from `data-whole`, so the
 *  element's text is the words once, as a check or a screen reader reads them. */
export function OneLine({ text, className, down = false, role }: { text: string; className?: string; down?: boolean; role?: AriaRole }) {
  const line = useRef<HTMLSpanElement>(null);
  const [cut, setCut] = useState(false);
  useLayoutEffect(() => {
    const el = line.current;
    if (!el) return;
    const measure = () => setCut(el.scrollWidth > el.clientWidth);
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    measure();
    return () => observer.disconnect();
  }, [text]);
  return (
    <span className={cx('ca-oneline', down && 'is-down', className)} role={role} data-whole={cut ? text : undefined}>
      <span ref={line} className="ca-oneline-text">
        {text}
      </span>
    </span>
  );
}

/** Keys that are a speck at a cap's size (⌃`'s backtick), which a cap sets larger so they read. */
const MARK_KEY = /^[`'.,]$/;

export function Kbd({ keys }: { keys: string[] }) {
  return (
    <span className="ca-kbds">
      {capsSaid(keys).map((k, i) => (
        <kbd key={i} className={cx('ca-kbd', MARK_KEY.test(k) && 'is-mark')}>
          {k}
        </kbd>
      ))}
    </span>
  );
}
