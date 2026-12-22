// The end of a session's one-line row (LaneRow.tsx `AgentRow`): only what would change which row
// you open next, since the panel beside the list has the rest. In order, what its heading and glyph
// don't say (insights.ts `rowWords`), who works for it (`children`), its labels as dots, and then
// two columns that line up down the list: where it is and its PRs (SessionPrs.tsx). Something wrong
// is a pill, and everything else is grey words or an icon. Short of room the words drop off whole
// from the left, and the title and the two columns stay.

import { useContext, type ReactNode } from 'react';
import { rowWords, type RowWord } from '../insights';
import { prStand } from '../prStatus';
import { ALL_PROJECTS } from '../quick';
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
  const labels = s.labels ?? [];
  return (
    <span className="ca-rowend">
      {/* From the right, so that short of room who works for it goes first, then the words. */}
      <span className="ca-rowend-words">
        <PrWords prs={prs} />
        {rowWords(s).reverse().map((w) => <Word key={w.label} w={w} />)}
        <ProviderFlagChip session={s} />
        <span className="ca-rowend-who">{children}</span>
      </span>
      {labels.length > 0 && (
        <span className="ca-rowend-labels">
          {labels.map((l) => (
            <i
              key={l.id}
              className={cx('ca-labeldot', `is-${l.color}`)}
              role="img"
              aria-label={l.name}
              title={onFilterLabel ? `Labelled ${l.name}. Double-click to show only “${l.name}”.` : `Labelled ${l.name}`}
              onDoubleClick={
                onFilterLabel &&
                ((e) => {
                  e.stopPropagation();
                  onFilterLabel(l);
                })
              }
            />
          ))}
        </span>
      )}
      {place ? <Place lane={lane} session={s} named={named} /> : <span className="ca-rowend-place" />}
      <SessionPrs prs={prs} sessionKey={s.key} now={now} acts={prActs} />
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
