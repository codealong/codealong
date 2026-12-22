// A session's PRs on its one-line row (RowEnd.tsx): one icon, green once one is
// approved, and how many are open when there's more than one. What holds one up is its agent's. Resting the pointer
// on it brings up a card (HoverCard.tsx): of the PR itself when it's the only one (PrLink.tsx
// `usePrCard`), else of every one, the ones that need something first, with the merged and closed
// ones folded at its foot. A click on one there shows it in the panel, its arrow
// opens it on GitHub, and a right-click has its menu. A click on the icon is the row's.

import { createContext, useContext, useMemo, useState, type MouseEvent } from 'react';
import { ago } from '../format';
import { isOpenPr, workedOn } from '../lanes';
import type { PrSessionsElsewhere } from '../boardLists';
import { prRefOf } from '../prLinks';
import { prStand, staleWords, worstFirst } from '../prStatus';
import type { Pr, PrItem } from '../types';
import { HoverCard, useHoverCard, type HoverCardState } from './HoverCard';
import { BoardPrs, cx, Icon, PR_WORD } from './primitives';
import { usePrCard } from './PrLink';

/** The PRs other Macs of yours say their sessions worked on (boardLists.ts `prSessionsOf`). */
export const PrsElsewhere = createContext<PrSessionsElsewhere | undefined>(undefined);

export interface PrActs {
  onMenu?: (pr: Pr) => void;
  onShow?: (pr: Pr) => void;
  onOpen?: (pr: Pr) => void;
}

type RowPr = Pr & Partial<Pick<PrItem, 'repo' | 'reviewRequested' | 'reviewersAsked' | 'deploy' | 'turn'>>;

const count = (n: number, one: string) => `${n} ${one}${n === 1 ? '' : 's'}`;

/** A row's PRs as the board has them, which says more than a worktree's own record of its PR, the
 *  one that needs something first. */
export function useRowPrs(prs: readonly Pr[]): RowPr[] {
  const board = useContext(BoardPrs);
  return useMemo(() => worstFirst(prs.map((p): RowPr => board.get(p.url.toLowerCase()) ?? p)), [prs, board]);
}

/** A PR's icon. On a row (`quiet`) it says only that it's approved: a check that fails or a conflict is
 *  the agent's to fix, and it's told of it (nudges.rs), so the row doesn't call you over for one. */
function PrGlyph({ pr, size = 14, quiet = false }: { pr: RowPr; size?: number; quiet?: boolean }) {
  const real = prStand(pr);
  const st = quiet && (real.tone === 'alert' || real.tone === 'attn') ? { icon: pr.state === 'draft' ? 'pr-draft' : 'pr', tone: 'plain' } : real;
  return (
    <span className={`ca-prglyph is-${st.tone}`}>
      <Icon name={st.icon} size={size} stroke={1.75} />
    </span>
  );
}

/** The icon, in a place of its own whether or not the row has a PR, so they line up. A merged or
 *  closed one is left to the session's panel. */
export function SessionPrs({ prs, sessionKeys, now, acts }: { prs: readonly RowPr[]; sessionKeys: readonly string[]; now: number; acts: PrActs }) {
  const open = prs.filter(isOpenPr);
  if (open.length === 0) return <span className="ca-rowend-pr" />;
  return open.length === 1 ? <OnePr pr={open[0]} acts={acts} /> : <ManyPrs open={open} sessionKeys={sessionKeys} now={now} acts={acts} />;
}

/** Where a PR stands in words, its state's where nothing holds it up. */
function standWords(pr: RowPr): string {
  if (staleWords(pr)) return prStand(pr).says ?? 'Approved before its latest commits';
  if (pr.state === 'changes') return prStand(pr).says ?? 'Re-review asked for';
  return prStand(pr).says ?? PR_WORD[pr.state];
}

const said = (pr: RowPr) => `#${pr.number} ${standWords(pr)}: ${pr.title}`;

function OnePr({ pr, acts }: { pr: RowPr; acts: PrActs }) {
  const ref = prRefOf(pr.url);
  return ref ? <HoveredPr pr={pr} prRef={ref} acts={acts} /> : <span className="ca-rowend-pr" title={said(pr)}><PrGlyph pr={pr} quiet /></span>;
}

function HoveredPr({ pr, prRef, acts }: { pr: RowPr; prRef: NonNullable<ReturnType<typeof prRefOf>>; acts: PrActs }) {
  const c = usePrCard(pr.url, prRef);
  return (
    <span
      ref={(el) => void (c.anchor.current = el)}
      className="ca-rowend-pr"
      aria-label={said(pr)}
      title={c.hosted ? undefined : said(pr)}
      onMouseEnter={c.hosted ? c.show : undefined}
      onMouseLeave={c.hosted ? c.hide : undefined}
      onContextMenu={menuOf(pr, acts, c.close)}
    >
      <PrGlyph pr={pr} quiet />
      {c.card}
    </span>
  );
}

/** A right-click on a PR shows its menu, not the row's. */
function menuOf(pr: Pr, acts: PrActs, close: () => void) {
  if (!acts.onMenu) return undefined;
  return (e: MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
    close();
    acts.onMenu?.(pr);
  };
}

function ManyPrs({ open, sessionKeys, now, acts }: { open: readonly RowPr[]; sessionKeys: readonly string[]; now: number; acts: PrActs }) {
  const card = useHoverCard();
  return (
    <span ref={(el) => void (card.anchor.current = el)} className="ca-rowend-pr" aria-label={`${count(open.length, 'open PR')}. ${said(open[0])}`} onMouseEnter={card.show} onMouseLeave={card.hide}>
      <PrGlyph pr={open.find((p) => prStand(p).tone === 'pass') ?? open[0]} quiet />
      <span className="ca-rowend-count">{open.length}</span>
      {card.open && <SessionPrsCard card={card} open={open} sessionKeys={sessionKeys} now={now} acts={acts} />}
    </span>
  );
}

const listed = (names: string[]) => (names.length < 2 ? names.join('') : `${names.slice(0, -1).join(', ')} and ${names.at(-1)}`);

/** Where a PR stands, then its review and its checks, as its line on the card says them. */
export function prFactWords(pr: RowPr): string[] {
  const c = pr.checks;
  const stand = prStand(pr);
  const waits = [...(pr.reviewRequested ? ['you'] : []), ...(pr.reviewersAsked ?? [])];
  return [
    stand.says ? (pr.state === 'approved' ? 'approved' : pr.state === 'draft' ? 'draft' : '') : '',
    waits.length > 0 ? `waits on ${listed(waits)}` : '',
    c.failed > 0 ? '' : c.pending > 0 ? `${count(c.pending, 'check')} running` : c.passed > 0 ? `${count(c.passed, 'check')} passed` : '',
  ].filter(Boolean);
}

function SessionPrsCard({ card, open, sessionKeys, now, acts }: { card: HoverCardState; open: readonly RowPr[]; sessionKeys: readonly string[]; now: number; acts: PrActs }) {
  const board = useContext(BoardPrs);
  const [unfolded, setUnfolded] = useState(false);
  const elsewhere = useContext(PrsElsewhere);
  // A helper's PR is its session's only while open, unless the session took it over (lanes.ts
  // `sessionPrs`), as the board links them.
  const done = useMemo(
    () => [...board.values()].filter((p) => !isOpenPr(p) && sessionKeys.some((k) => { const w = workedOn(p, k, elsewhere); return !!w && !w.viaHelper; })).sort((a, b) => (b.mergedAt ?? b.closedAt ?? b.updatedAt) - (a.mergedAt ?? a.closedAt ?? a.updatedAt)),
    [board, sessionKeys, elsewhere],
  );
  const merged = done.filter((p) => p.state === 'merged').length;
  const closed = done.length - merged;
  return (
    <HoverCard card={card} label="Its PRs" className="ca-prscard">
      <div className="ca-hovercard-head">{count(open.length, 'open PR')}</div>
      <div className="ca-prscard-list" role="list">
        {open.map((p) => <PrLine key={p.url} pr={p} now={now} card={card} acts={acts} />)}
      </div>
      {done.length > 0 && (
        <button type="button" className="ca-prscard-fold" aria-expanded={unfolded} onClick={() => setUnfolded((u) => !u)}>
          <Icon name={unfolded ? 'chevron-down' : 'chevron-right'} size={12} />
          {[merged > 0 && `${merged} merged`, closed > 0 && `${closed} closed`].filter(Boolean).join(', ')}
        </button>
      )}
      {unfolded && (
        <div className="ca-prscard-list" role="list">
          {done.map((p) => <PrLine key={p.url} pr={p} now={now} card={card} acts={acts} />)}
        </div>
      )}
    </HoverCard>
  );
}

function PrLine({ pr, now, card, acts }: { pr: RowPr; now: number; card: HoverCardState; acts: PrActs }) {
  const act = (f?: (pr: Pr) => void) => {
    card.close();
    f?.(pr);
  };
  const stand = prStand(pr);
  const over = !isOpenPr(pr);
  return (
    <div role="listitem" className={cx('ca-prscard-row', over && 'is-over')} onContextMenu={menuOf(pr, acts, card.close)}>
      <button type="button" className="ca-prscard-main" title={`${pr.title}\nClick to show it here`} onClick={() => act(acts.onShow)}>
        <PrGlyph pr={pr} />
        <span className="ca-prscard-text">
          <span className="ca-prscard-title">{pr.title}</span>
          <span className="ca-prscard-facts">
            <code>#{pr.number}</code>
            {pr.repo && ` ${pr.repo}`}
            {!over && (
              <>
                {' · '}
                <b className={`is-${stand.tone}`}>{standWords(pr)}</b>
                {prFactWords(pr).map((w) => ` · ${w}`)}
              </>
            )}
          </span>
        </span>
        <span className="ca-prscard-age">{ago(pr.mergedAt ?? pr.closedAt ?? pr.updatedAt, now)}</span>
      </button>
      {acts.onOpen && (
        <button type="button" className="ca-prscard-open" aria-label="Open on GitHub" title="Open it on GitHub" onClick={() => act(acts.onOpen)}>
          <Icon name="arrow-up-right" size={12} />
        </button>
      )}
    </div>
  );
}
