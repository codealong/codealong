// The chips of a session that goes ahead of the rest of what waits on you, one for each kind: moved
// to the top, having paged you, on urgent work, and Loud. The same wherever a session shows (its row,
// its header, the quick panel), with raised.ts's words. Why is what you decide by, so a header says
// it on the chip; a row has room for the word alone, and says why as you point at it.

import { loudWords, movedWords, pagedLabel, pagedWords, urgentWords, type Ahead } from '../raised';
import type { Raised } from '../types';
import { Chip, Icon } from './primitives';

function Mark({ of, kind, icon, label, title, brief }: { of: Raised; kind: string; icon: string; label: string; title: string; brief: boolean }) {
  return (
    <Chip className={`ca-aheadchip is-${kind}`} title={title}>
      <Icon name={icon} size={12} />
      <b>{label}</b>
      {!brief && of.note && <span className="ca-aheadchip-why">{of.note}</span>}
    </Chip>
  );
}

/** What has a session ahead of the rest, the one the queues go by first (lanes.ts `byRaise`).
 *  `brief` leaves why to the tooltip, on a line of a list. */
export function AheadChips({ of, now, brief = false }: { of: Ahead; now: number; brief?: boolean }) {
  const moved = of.raised && !of.raised.kind ? of.raised : undefined;
  return (
    <>
      {moved && <Mark of={moved} kind="moved" icon="arrow-up" label="Top" title={movedWords(moved)} brief={brief} />}
      {of.paged && <Mark of={of.paged} kind="paged" icon="bell-ringing" label={pagedLabel(of.paged)} title={pagedWords(of.paged, now)} brief={brief} />}
      {of.urgent && <Mark of={of.urgent} kind="urgent" icon="urgent" label="Urgent" title={urgentWords(of.urgent)} brief={brief} />}
      {of.loud && <Mark of={of.loud} kind="loud" icon="volume" label="Loud" title={loudWords(of.loud)} brief={brief} />}
    </>
  );
}
