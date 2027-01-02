// The end of a one-line row: a session's (LaneRow.tsx `AgentRow`), and the pieces a PR's, a todo's
// and a schedule's are made of (`EndWords`, `ProjectTile`, `LabelDots`; rowEnds.ts has their words).
// Only what would change which row you open next, since the panel beside the list has the rest. In
// order, what its heading and glyph don't say (insights.ts `rowWords`), what it uses of the CPU
// while that's a lot (CpuBits.tsx), who works for it
// (`children`), its labels as dots, and then two columns that line up down the list: its project's
// picture, which goes where every row would show the same one, and its PRs (SessionPrs.tsx).
// Something wrong is a pill, and everything else is grey words or an icon. Short of room the words
// drop off whole from the left, and the title and the two columns stay.

import { useContext, useMemo, type ReactNode } from 'react';
import { rowWords, type RowWord } from '../insights';
import { ALL_PROJECTS } from '../quick';
import type { EndWord } from '../rowEnds';
import { branchLabel } from '../lanes';
import type { Label, Lane, Session } from '../types';
import { ProjectIcon, ProjectShown, useProjectAvatar } from './ProjectSaid';
import { RowCpu } from './CpuBits';
import { ProviderFlagChip } from './InsightBits';
import { cx, Icon } from './primitives';
import { HoverCard, useHoverCard } from './HoverCard';
import { SessionPrs, type PrActs, type useRowPrs } from './SessionPrs';

function Word({ w }: { w: RowWord }) {
  return (
    <span className={w.pill ? `ca-chip ca-insight is-${w.tone}` : 'ca-rowend-word'} title={w.title}>
      {w.icon && <Icon name={w.icon} size={12} />}
      {w.label}
    </span>
  );
}

/** Whether rows say which project they're in: not under one project, or under its heading, where
 *  every row would say the same. The column goes then, and the rest of the row is as it is under all. */
export function useSaysProject(): boolean {
  const shown = useContext(ProjectShown);
  return shown === null || shown === ALL_PROJECTS;
}

/** Where a row is, in the column every list has for it: its project's picture, or a folder. Resting
 *  the pointer on it says which: the project and `repo`, then what else is known of the place. */
export function ProjectTile({ project, repo, more = [], icon = 'folder' }: { project: string | null | undefined; repo?: string; more?: readonly (string | null | undefined)[]; icon?: string }) {
  const says = useSaysProject();
  const avatar = useProjectAvatar(project);
  const card = useHoverCard();
  if (!says) return null;
  if (!project && !repo) return <span className="ca-rowend-place" />;
  // A repo named as its project is said once.
  const name = [project, repo?.toLowerCase() === project?.toLowerCase() ? null : repo].filter(Boolean).join(' / ');
  const drawn = <Icon name={icon} size={14} />;
  return (
    <span ref={(el) => void (card.anchor.current = el)} className="ca-rowend-place" role="img" aria-label={name} onMouseEnter={card.show} onMouseLeave={card.hide}>
      {avatar && icon === 'folder' ? <ProjectIcon src={avatar} size={14} fallback={drawn} /> : drawn}
      {card.open && (
        <HoverCard card={card} label="Where it is" className="ca-placecard">
          <strong>{name}</strong>
          {more.filter(Boolean).map((m) => (
            <span key={m} className="ca-hovercard-meta">
              {m}
            </span>
          ))}
        </HoverCard>
      )}
    </span>
  );
}

/** Where a session works, as its row's end says it. */
export function Place({ lane, session: { orchestrator: o } }: { lane: Lane; session: Session }) {
  if (o) return <ProjectTile project={o.project ?? ALL_PROJECTS} icon="compass" more={['It keeps watch over their sessions']} />;
  const branch = branchLabel(lane);
  return <ProjectTile project={lane.project} repo={lane.repo} more={[lane.origin !== 'main' && lane.callsign !== lane.repo ? lane.callsign : null, branch && `on ${branch}`, lane.device && `On ${lane.device.name}`]} />;
}

/** Words of a row's end, or none. */
export function EndWords({ word, title }: { word: EndWord | null; title?: string }) {
  return word && <span className={cx('ca-rowend-word', word.tone && `is-${word.tone}`)} title={title}>{word.text}</span>;
}

export function LabelDots({ labels, onFilter }: { labels: readonly Pick<Label, 'id' | 'name' | 'color'>[]; onFilter?: (label: Label) => void }) {
  if (labels.length === 0) return null;
  return (
    <span className="ca-rowend-labels">
      {labels.map((l) => (
        <i
          key={l.id}
          className={cx('ca-labeldot', `is-${l.color}`)}
          role="img"
          aria-label={l.name}
          title={onFilter ? `Labelled ${l.name}. Double-click to show only “${l.name}”.` : `Labelled ${l.name}`}
          onDoubleClick={
            onFilter &&
            ((e) => {
              e.stopPropagation();
              onFilter(l as Label);
            })
          }
        />
      ))}
    </span>
  );
}

interface RowEndProps {
  s: Session;
  lane: Lane;
  now: number;
  prs: ReturnType<typeof useRowPrs>;
  prActs: PrActs;
  /** Where it is: said, only its column's room kept where its session's row says it, or no column
   *  where the heading over it all does. */
  place: 'said' | 'room' | 'none';
  onFilterLabel?: (label: Label) => void;
  /** The list is sorted by CPU, which its last column says. */
  byCpu?: boolean;
  children: ReactNode;
}

export function RowEnd({ s, lane, now, prs, prActs, place, onFilterLabel, byCpu = false, children }: RowEndProps) {
  const says = useSaysProject();
  const keys = useMemo(() => [s.key], [s.key]);
  return (
    <span className="ca-rowend">
      {/* From the right, so that short of room who works for it goes first, then the words. */}
      <span className="ca-rowend-words">
        {!byCpu && <RowCpu sessionKey={s.key} className="ca-rowend-word ca-rowcpu" />}
        {rowWords(s, now).reverse().map((w) => <Word key={w.label} w={w} />)}
        <ProviderFlagChip session={s} />
        <span className="ca-rowend-who">{children}</span>
      </span>
      <LabelDots labels={s.labels ?? []} onFilter={onFilterLabel} />
      {place === 'said' ? <Place lane={lane} session={s} /> : place === 'room' && says && <span className="ca-rowend-place" />}
      <SessionPrs prs={prs} sessionKeys={keys} now={now} acts={prActs} />
    </span>
  );
}
