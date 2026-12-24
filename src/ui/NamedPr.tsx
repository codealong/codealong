// A PR a team's talk names that the board doesn't have (teamPrs.ts `standIn`), in the panel: read
// from GitHub, it shows as every PR does. Until then, or where GitHub won't show it to you, the
// panel says so.
import type { ReactNode } from 'react';
import type { PrItem } from '../types';
import { PanelHead } from './PanelHead';
import { usePrFromGitHub } from './PrLink';
import { ProjectPrefix } from './ProjectSaid';
import type { PrRowItem } from './PrsView';

export function NamedPr({ item, whole }: { item: PrRowItem; whole: (pr: PrItem) => ReactNode }) {
  const { pr } = item;
  const asked = usePrFromGitHub(pr.repoSlug, pr.number);
  // GitHub doesn't say whose project it is: with no checkout here, it's the team's, whose settings
  // say what may read its comments (`[projects] decisions`).
  if (asked?.item) return whole({ ...asked.item, project: asked.item.project || pr.project });
  return (
    <aside className="ca-insp ca-prpanel" aria-label={`#${pr.number} details`}>
      <PanelHead
        of="this PR"
        name={
          <>
            <span className="ca-insp-call">#{pr.number}</span>
            <h3 className="ca-prinsp-title">{pr.repo}</h3>
          </>
        }
      />
      <div className="ca-prinsp ca-prpanel-body">
        <header className="ca-prinsp-head is-named">
          <div className="ca-prinsp-meta">
            <ProjectPrefix project={pr.project} beside={[pr.repo]} />
            <span>{pr.repoSlug}</span>
          </div>
        </header>
        {asked?.error ? <p className="ca-empty">GitHub won’t show you this PR: {asked.error}</p> : <p className="ca-empty">Reading it from GitHub…</p>}
      </div>
    </aside>
  );
}
