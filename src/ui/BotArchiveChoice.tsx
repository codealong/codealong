// The choice of a bot's ask that archives idle sessions (bots/archive.rs, botArchive.ts), among
// the ask's other choices in its tray (BotAsk.tsx): set apart with an archive mark, clickable
// `<SessionLink>` rows (checkboxes when several are offered so you can uncheck any to keep open),
// live board status checks, and its own button, whose click alone asks the engine to archive.

import { useContext, useMemo, useSyncExternalStore } from 'react';
import { allStaleNote, archiveButton, archiveSessionState, archiveTerms } from '../botArchive';
import { advanceClickHint, type QueueAdvance } from '../queue';
import type { AskArchive, AskArchiveSession } from '../types';
import { ImagesFrom } from './DescriptionEditor';
import { linkHost } from './PrLink';
import { Button, CheckBox, cx, Icon, Rich } from './primitives';
import { SessionLink } from './SessionLink';

/** What the card says of the archive: done, or refused with why. */
export interface ArchiveNote {
  text: string;
  error: boolean;
}

interface Props {
  archive: AskArchive;
  /** The tray answers, dismisses or archives now. */
  busy: boolean;
  archiving: boolean;
  /** What came of the last click: done, or refused with why. */
  note: ArchiveNote | null;
  done: boolean;
  /** Compact card (notch, peek, desktop): terms move to the button tooltip. */
  compact?: boolean;
  /** The bot runs on another machine, which archives them (`calls.rs` `bot_archive` refuses here). */
  elsewhere?: boolean;
  /** Set when archiving settles the bot's last open ask in a queue (for the ⌘-click hint in Sessions). */
  advance?: Pick<QueueAdvance, 'hasNext' | 'promptsAdvance'>;
  /** Session keys unchecked by the user, persisted in the ask's draft across folds and switches. */
  unchecked: readonly string[];
  onToggle: (key: string, on: boolean) => void;
  onArchive: (keys: string[], e?: Pick<MouseEvent, 'metaKey' | 'ctrlKey'>) => void;
}

/** Reads the live board for each offered session so already-archived or resumed sessions show
 *  their current state without an extra round-trip. */
function useLiveStates(sessions: readonly AskArchiveSession[]): readonly (string | null)[] {
  const away = useContext(ImagesFrom);
  // Subscribe to board updates through `linkHost` (the same store `SessionLink` reads).
  const sig = useSyncExternalStore(
    linkHost.subscribe,
    () => sessions.map((s) => archiveSessionState(s, linkHost.resolveSession(s.key, away)?.session) ?? '').join('\u0000'),
    () => sessions.map(() => '').join('\u0000'),
  );
  return useMemo(() => sig.split('\u0000').map((x) => (x === '' ? null : x)), [sig]);
}

export function BotArchiveChoice({ archive, busy, archiving, note, done, compact = false, elsewhere = false, advance, unchecked, onToggle, onArchive }: Props) {
  const sessions = archive.sessions;
  const states = useLiveStates(sessions);
  const excluded = useMemo(() => new Set(unchecked), [unchecked]);

  const eligible = useMemo(() => sessions.filter((_, i) => states[i] === null), [sessions, states]);
  const chosen = useMemo(() => eligible.filter((s) => !excluded.has(s.key)), [eligible, excluded]);
  const selected = useMemo(() => chosen.map((s) => s.key), [chosen]);

  const stale = allStaleNote(states);
  const there = elsewhere && !stale ? 'Its machine archives them: pick it in Codealong there.' : null;
  const said = note?.text ?? stale ?? there;
  const multi = sessions.length > 1;
  const terms = archiveTerms(chosen, eligible.length > 1);
  const btnLabel = archiving ? 'Archiving…' : archiveButton(selected.length, eligible.length);
  const tag = sessions.length === 1 ? 'Archives a session' : `Archives ${sessions.length} sessions`;

  return (
    <article
      className={cx('ca-askarchive', stale && 'is-stale', note?.error && 'is-refused', done && 'is-done', compact && 'is-compact')}
      aria-label={`${archive.option}: ${btnLabel}`}
    >
      <header className="ca-askarchive-head">
        <Icon name="archive" size={14} className="ca-askarchive-mark" />
        <span className="ca-askarchive-option">
          <Rich text={archive.option} now={0} />
        </span>
        <span className="ca-askarchive-tag">{tag}</span>
      </header>
      <ul className="ca-askarchive-list" role="list">
        {sessions.map((s, i) => {
          const state = states[i];
          const label = s.title || s.key;
          const checked = state === null && !excluded.has(s.key);
          const checkDisabled = busy || done || state !== null || elsewhere;
          return (
            <li key={s.key} className={cx('ca-askarchive-row', state && 'is-stale')}>
              {multi && (
                <label className={cx('ca-askarchive-check', checkDisabled && 'is-disabled')}>
                  <CheckBox
                    checked={checked}
                    disabled={checkDisabled}
                    ariaLabel={`Archive ${label}`}
                    onChange={(on) => onToggle(s.key, on)}
                  />
                </label>
              )}
              <div className="ca-askarchive-item">
                <div className="ca-askarchive-title">
                  <SessionLink name={s.key} unknown={label}>
                    {label}
                  </SessionLink>
                  {state && <span className="ca-askarchive-state">{state}</span>}
                </div>
                {s.reason && !state && <span className="ca-askarchive-reason">{s.reason}</span>}
              </div>
            </li>
          );
        })}
      </ul>
      {!compact && !stale && <p className="ca-askarchive-terms">{terms}</p>}
      <footer className="ca-askarchive-foot">
        {said && (
          <span className={cx('ca-askarchive-note', note?.error && 'is-error')} role={note?.error ? 'alert' : 'status'}>
            {done && <Icon name="check" size={12} stroke={2.25} />}
            {said}
          </span>
        )}
        {!stale && !done && !there && (
          <Button
            variant="primary"
            size="sm"
            icon="archive"
            className="ca-askarchive-go"
            disabled={busy || selected.length === 0}
            title={advanceClickHint(compact ? terms : undefined, advance, true)}
            onClick={(e) => onArchive(selected, e)}
          >
            {btnLabel}
          </Button>
        )}
      </footer>
    </article>
  );
}
