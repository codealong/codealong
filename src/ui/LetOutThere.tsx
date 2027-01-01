// The card of a message leaving a boundary for a session on another of your machines (the engine's
// letout/there.rs): that session's account and whether a boundary keeps it there, the text, and the
// pictures that go with it. The text shows as it's written, not as Markdown, and what wouldn't show
// in it says so (`seen`), since what you send is exactly this.

import { sizeWords } from '../filePreview';
import { untilWords } from '../snooze';
import type { CrossingThere, KeptThere } from '../types';
import { ImagesFrom, KeptImage } from './DescriptionEditor';
import { cx, Icon } from './primitives';

function keptWords(kept: KeptThere): string {
  switch (kept.is) {
    case 'same':
      return `Also in ${kept.name} there`;
    case 'other':
      return `In another boundary there, ${kept.name}`;
    case 'none':
      return 'In no boundary there';
    default:
      return 'Its boundary isn’t known';
  }
}

/** Characters that show as nothing, or turn the words around them about: soft hyphens, zero-width
 *  spaces and marks (but the joiner emoji are made with), what sets a direction, and tags. */
const UNSEEN = /[\u{AD}\u{200B}\u{200C}\u{200E}\u{200F}\u{202A}-\u{202E}\u{2060}-\u{2069}\u{FEFF}\u{E0000}-\u{E007F}]/gu;

/** `text` with each character you couldn't see written out. */
export function seen(text: string): string {
  return text.replace(UNSEEN, (c) => `⟨U+${(c.codePointAt(0) ?? 0).toString(16).toUpperCase().padStart(4, '0')}⟩`);
}

export function LetOutThere({ there, text, from }: { there: CrossingThere; text: string; from: string | null }) {
  return (
    <>
      <div className="ca-letout-to ca-chips">
        <span className={cx('ca-letout-fact', there.kept.is !== 'same' && 'is-out')}>
          <Icon name="lock" size={11} />
          {keptWords(there.kept)}
        </span>
        {there.account && <span className="ca-letout-fact">{there.account}</span>}
      </div>
      <pre className="ca-letout-text">{seen(text)}</pre>
      {!!there.files?.length && (
        <ImagesFrom.Provider value={from}>
          <div className="ca-letout-files">
            {there.files.map((f) => (
              <figure key={f.path}>
                <KeptImage name={f.path.replace(/^images\//, '')} alt={f.name} />
                <figcaption>
                  {seen(f.name)} <span>{sizeWords(f.size)}</span>
                </figcaption>
              </figure>
            ))}
          </div>
        </ImagesFrom.Provider>
      )}
    </>
  );
}

/** What its foot and buttons say. */
export function thereCopy(there: CrossingThere, now: number) {
  const on = there.machine;
  const stopped = there.stopped ? `It isn’t running, so ${on} may ask you to resume it. ` : '';
  return {
    warn: !!there.failed,
    says: there.failed ? `${there.failed} It wasn’t sent, and is held here until ${untilWords(there.until, now)}.` : `${stopped}Goes once, as this agent’s message, not yours.`,
    allows: `Send exactly this to that session on ${on}, once`,
    allowLabel: there.failed ? 'Send again' : 'Send',
    denyLabel: 'Don’t send',
    busy: 'Sending…',
  };
}
