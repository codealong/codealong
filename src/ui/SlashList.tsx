// The list a reply box shows while a slash and the start of a name are typed: Codealong's own
// commands (slash.ts), then the session's skills (skills.ts). ↑ ↓ choose, ⇥ or ⏎ finishes the
// name, and the box keeps the keyboard throughout: the list is drawn, not focused. A team's boxes
// list the people an @ names the same way (TeamMentions.tsx), with their `sigil` and `label`.

import { useEffect, useRef } from 'react';
import { cx } from './primitives';

export interface SlashOption {
  /** As typed after the slash. */
  name: string;
  /** What may follow it. */
  hint?: string;
  about: string;
  /** Codealong's own, which acts on the session from here instead of going to it. */
  own?: boolean;
  /** What tells it from another of the same name: a teammate's id. */
  id?: string;
}

export function SlashList({ options, active, onPick, onHover, sigil = '/', label = 'Commands and skills' }: { options: SlashOption[]; active: number; onPick: (o: SlashOption) => void; onHover: (i: number) => void; sigil?: string; label?: string }) {
  const list = useRef<HTMLDivElement>(null);
  useEffect(() => {
    list.current?.querySelector('.is-active')?.scrollIntoView({ block: 'nearest' });
  }, [active]);
  return (
    <div ref={list} className={cx('ca-slash', sigil !== '/' && 'is-names')} role="listbox" aria-label={label}>
      {options.map((o, i) => (
        <div
          key={o.id ?? `${o.own ? 'own' : 'skill'}:${o.name}`}
          role="option"
          aria-selected={i === active}
          className={cx('ca-slash-row', i === active && 'is-active')}
          title={o.about}
          // The box keeps the cursor.
          onMouseDown={(e) => e.preventDefault()}
          onMouseMove={() => i !== active && onHover(i)}
          onClick={() => onPick(o)}
        >
          <span className="ca-slash-name">
            {sigil}
            {o.name}
            {o.hint && <span className="ca-slash-hint"> {o.hint}</span>}
          </span>
          <span className="ca-slash-about">{o.own ? `Codealong: ${o.about}` : o.about}</span>
        </div>
      ))}
    </div>
  );
}
