// The end of a one-line row: a session's (LaneRow.tsx `AgentRow`), and the pieces a PR's, a todo's
// and a schedule's are made of (`EndWords`, `ProjectTile`, `LabelDots`; rowEnds.ts has their words). Only what would change which row
// you open next, since the panel beside the list has the rest. In order, what its heading and glyph
// don't say (insights.ts `rowWords`), who works for it (`children`), its labels as dots, and then
// two columns that line up down the list: where it is and its PRs (SessionPrs.tsx). Something wrong
// is a pill, and everything else is grey words or an icon. Short of room the words drop off whole
// from the left, and the title and the two columns stay.

import { useContext, useMemo, type ReactNode } from 'react';
import { rowWords, type RowWord } from '../insights';
import { prStand } from '../prStatus';
import { ALL_PROJECTS } from '../quick';
import type { EndWord } from '../rowEnds';
import { worktreeChipParts } from '../rowSignal';
import type { Label, Lane, Session } from '../types';
import { ProjectIcon, ProjectShown, useProjectAvatar, useProjectSaid } from './ProjectSaid';
import { ProviderFlagChip } from './InsightBits';
import { cx, Icon } from './primitives';
import { SessionPrs, type PrActs, type useRowPrs } from './SessionPrs';

/** A repo's name less its project's, which every row under one project would repeat: `northwind-app`
 *  is `app` in Northwind. The whole name when nothing is left. */
export function shortRepo(name: string, project: string | null | undefined): string {
  const p = project?.toLowerCase().replace(/\s+/g, '-');
  return p && name.toLowerCase().startsWith(`${p}-`) && name.length > p.length + 1 ? name.slice(p.length + 1) : name;
}

function Word({ w }: { w: RowWord }) {
  return (
    <span className={w.pill ? `ca-chip ca-insight is-${w.tone}` : 'ca-rowend-word'} title={w.title}>
      {w.label}
    </span>
  );
}

/** Where a session is: its project's picture, or a folder; under one project, whose picture would
 *  be on every row, the repo in words. `named` says the worktree where the heading has the rest.
 *  Nothing else on the row names the project a picture or a folder stands for, so its tooltip does,
 *  on a line before the path. */
function Place({ lane, session, named }: { lane: Lane; session: Session; named: boolean }) {
  const shown = useContext(ProjectShown);
  const avatar = useProjectAvatar(lane.project);
  const said = useProjectSaid(lane.project);
  const o = session.orchestrator;
  const title = `${lane.device ? `On ${lane.device.name}: ` : ''}${o ? `The orchestrator for ${o.project ?? 'every project'}` : lane.path}`;
  const one = shown !== null && shown !== ALL_PROJECTS && lane.project === shown;
  if ((one || named) && !o)
    return (
      <span className="ca-rowend-place" title={title}>
        <span className="ca-rowend-repo">{shortRepo(worktreeChipParts(lane, shown, { short: true, alwaysName: named }).name, lane.project)}</span>
      </span>
    );
  const icon = <Icon name={o ? 'compass' : 'folder'} size={14} />;
  return (
    <span className="ca-rowend-place" title={said && !o ? `${said}\n${title}` : title}>
      {avatar ? <ProjectIcon src={avatar} size={14} fallback={icon} /> : icon}
    </span>
  );
}

/** A project's picture on a row under every project, or a folder; nothing under one, where it would be
 *  on every row, but the `repo` where the row has one to say. */
export function ProjectTile({ project, repo, title }: { project: string | null | undefined; repo?: string; title?: string }) {
  const shown = useContext(ProjectShown);
  const avatar = useProjectAvatar(project);
  const one = shown !== null && shown !== ALL_PROJECTS;
  return (
    <span className="ca-rowend-place" title={title ?? project ?? undefined}>
      {one ? repo && <span className="ca-rowend-repo">{shortRepo(repo, project)}</span> : project && (avatar ? <ProjectIcon src={avatar} size={14} fallback={<Icon name="folder" size={14} />} /> : <Icon name="folder" size={14} />)}
    </span>
  );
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
  /** Whether to say where it is, which its heading or its session's row may already. */
  place: boolean;
  named: boolean;
  onFilterLabel?: (label: Label) => void;
  children: ReactNode;
}

export function RowEnd({ s, lane, now, prs, prActs, place, named, onFilterLabel, children }: RowEndProps) {
  const keys = useMemo(() => [s.key], [s.key]);
  return (
    <span className="ca-rowend">
      {/* From the right, so that short of room who works for it goes first, then the words. */}
      <span className="ca-rowend-words">
        <PrWords prs={prs} />
        {rowWords(s).reverse().map((w) => <Word key={w.label} w={w} />)}
        <ProviderFlagChip session={s} />
        <span className="ca-rowend-who">{children}</span>
      </span>
      <LabelDots labels={s.labels ?? []} onFilter={onFilterLabel} />
      {place ? <Place lane={lane} session={s} named={named} /> : <span className="ca-rowend-place" />}
      <SessionPrs prs={prs} sessionKeys={keys} now={now} acts={prActs} />
    </span>
  );
}

/** What holds up the PR that needs something most, in its color. */
function PrWords({ prs }: { prs: RowEndProps['prs'] }) {
  const lead = prs.find((p) => p.state !== 'merged' && p.state !== 'closed');
  const st = lead && prStand(lead);
  if (!lead || !st?.says) return null;
  return (
    <span className={`ca-rowend-word is-${st.tone}`} title={`#${lead.number} ${lead.title}`}>
      {st.says}
    </span>
  );
}
