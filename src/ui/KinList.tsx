// The list of sessions in a header, a line each: what came of a session, under its title
// (SessionHeader.tsx `CameTree`), and the sessions behind a PR, a todo or a schedule, under its own
// (PanelSession.tsx `PanelSessions`). A long one scrolls in its place, fading at an edge with more
// past it, and what's finished folds under Show N finished, which stays put below.

import { useEffect, useRef, useState, type ReactNode } from 'react';
import type { KinHow } from '../lineage';
import { cx, Icon } from './primitives';

/** How a session came of the one it hangs from, where that isn't just that its agent started it. */
export function KinIcon({ how }: { how: KinHow }) {
  if (how === 'started') return null;
  return <Icon name={how === 'fork' ? 'git-fork' : how === 'helper' ? 'subtask' : 'user'} size={11} />;
}

/** The rows, in their scroller. `rows` are their keys, in order, `label` what a screen reader calls
 *  the list. */
export function KinList({ label, rows, children }: { label: string; rows: string[]; children: ReactNode }) {
  const listRef = useRef<HTMLDivElement>(null);
  const [more, setMore] = useState({ start: false, end: false });
  const count = rows.length;
  const firstKey = rows[0] ?? null;
  const lastKey = rows[count - 1] ?? null;

  // Fallback for WebViews without scroll-driven animations (`animation-timeline: scroll()`):
  // observe the first and last rows inside the scroller so the top/bottom fade classes appear only
  // when more rows sit beyond that edge.
  useEffect(() => {
    const el = listRef.current;
    if (!el || count === 0) {
      setMore((m) => (m.start || m.end ? { start: false, end: false } : m));
      return;
    }
    if (typeof CSS !== 'undefined' && typeof CSS.supports === 'function' && CSS.supports('animation-timeline', 'scroll()')) return;
    if (typeof IntersectionObserver === 'undefined') return;
    const first = el.firstElementChild;
    const last = el.lastElementChild;
    if (!first || !last) return;
    const observer = new IntersectionObserver(
      (entries) => {
        setMore((prev) => {
          let { start, end } = prev;
          for (const { target, intersectionRatio } of entries) {
            if (target === first) start = intersectionRatio < 1;
            if (target === last) end = intersectionRatio < 1;
          }
          return start === prev.start && end === prev.end ? prev : { start, end };
        });
      },
      { root: el, threshold: 1, rootMargin: '1px' },
    );
    observer.observe(first);
    if (last !== first) observer.observe(last);
    return () => observer.disconnect();
  }, [count, firstKey, lastKey]);

  return (
    <div ref={listRef} className={cx('ca-sessinsp-kids', more.start && 'more-start', more.end && 'more-end')} role="list" aria-label={label}>
      {children}
    </div>
  );
}

/** Show N finished, or Hide finished once they show; `folded` names them for its tooltip. In a
 *  session's tree it hangs too: `on` from the rows above, or `alone` from the title. */
export function FinishedFold({ open, folded, onToggle, hangs }: { open: boolean; folded: string[]; onToggle: () => void; hangs?: 'on' | 'alone' }) {
  return (
    <button type="button" className={cx('ca-quiet', 'ca-sessinsp-kids-more', hangs === 'on' && 'has-above')} aria-expanded={open} title={open ? 'Hide what’s finished' : folded.join('\n')} onClick={onToggle}>
      {hangs && <span className="ca-sessinsp-elbow" aria-hidden="true" />}
      <Icon name={open ? 'chevron-up' : 'chevron-down'} size={11} />
      {open ? 'Hide finished' : `Show ${folded.length} finished`}
    </button>
  );
}
