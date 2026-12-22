// A worktree named in a line of words: where a session works, in its header (SessionHeader.tsx),
// and where a PR, a todo or a session behind one is (PanelSession.tsx). A click shows the worktree
// where the window can, and a right-click gives its menu. A list's row names one with a chip
// (primitives.tsx `WorktreeChip`), as it does what else it names.

import { tildePath } from '../format';
import type { Lane } from '../types';
import { deviceLabel } from '../devices';
import { ProjectIcon, ProjectPrefix, useProjectAvatar } from './ProjectSaid';

/** `withDevice` says which of your other Macs it's on, where nothing beside it does. `note` is what
 *  else its tooltip says: how it stands against GitHub, say. */
export function LaneName({ lane, withDevice = false, note, onShow, onMenu }: { lane: Lane; withDevice?: boolean; note?: string | null; onShow?: () => void; onMenu?: () => void }) {
  // It leads with its project's org avatar where the window says the project, in the folder's
  // stead, as a worktree's chip does: the two side by side said the same thing twice.
  const avatar = useProjectAvatar(lane.project);
  const device = withDevice ? lane.device : undefined;
  const words = (
    <>
      {device ? <i className={`ca-labeldot is-${device.color}`} aria-hidden="true" /> : <ProjectIcon src={avatar} size={12} fallback />}
      {device && <span className="ca-lanename-device">{deviceLabel(device.name)}</span>}
      <ProjectPrefix project={lane.project} beside={[lane.callsign]} withIcon={false} />
      <span>{lane.callsign}</span>
    </>
  );
  const where = `${device ? `On ${device.name}: ` : ''}${tildePath(lane.path)}${note ? `\n${note}` : ''}`;
  if (!onShow) {
    return (
      <span className="ca-sessinsp-lane is-plain" title={where}>
        {words}
      </span>
    );
  }
  return (
    <button
      type="button"
      className="ca-sessinsp-lane"
      title={device || note ? `${where}\nClick to show it in Worktrees` : `Show ${lane.callsign}: ${where}`}
      onClick={onShow}
      onContextMenu={
        onMenu &&
        ((e) => {
          e.preventDefault();
          e.stopPropagation();
          onMenu();
        })
      }
    >
      {words}
    </button>
  );
}
