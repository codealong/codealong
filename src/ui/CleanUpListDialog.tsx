// File › Clean up worktrees…: this machine's worktrees nothing happened in for a while, oldest
// first, each as Clean up's check finds it now (a dry run of the engine's cleanup.rs, asked one at
// a time, as each reads git and may look through its ignored folders). The ones with nothing in
// them to lose start ticked, to remove together; one the check keeps says why and names what only
// it has, its files and commits, with Delete… for one you mean to throw away
// (DeleteWorktreeDialog.tsx). Main checkouts, folders, reusable worktrees and ones a session runs
// in aren't listed. It removes only when you press the button, and the engine checks each again
// as it goes. Its rows are Close idle sessions' (CloseIdleDialog.css).

import { useEffect, useMemo, useRef, useState } from 'react';
import { removeWorktree, type Removal } from '../api';
import { agoPhrase, count } from '../format';
import { deleteItem } from '../menus/shared';
import { errorText } from '../report';
import type { Lane } from '../types';
import { cleanedSummary } from './CleanUpDialog';
import { WAITS } from './CloseIdleDialog';
import { DeleteWorktreeDialog, WorktreeLost } from './DeleteWorktreeDialog';
import { Button, CheckBox, Dialog, Icon, Seg } from './primitives';

/** When a worktree was last used: the board's last activity in it, or what its check found later
 *  (`used`, by lane id: its archived sessions, which the board leaves out, and when its folder was
 *  made, as one made today from an old commit has nothing newer). */
export function lastUsed(l: Lane, used: Record<string, number>): number {
  return Math.max(l.lastActivity, used[l.id] ?? 0);
}

/** The worktrees the list is about: this machine's, with their git read, that Clean up or Delete
 *  could take (not a main checkout, a folder, a reusable worktree, nor one a session runs in),
 *  unused for at least `afterMs`, oldest first; and how many more were used since. */
export function cleanUpCandidates(lanes: Lane[], now: number, afterMs: number, used: Record<string, number> = {}): { listed: Lane[]; fresh: number } {
  const could = lanes.filter(
    (l) => !l.device && l.cleanup && l.origin !== 'main' && l.origin !== 'folder' && !l.chats && !l.startsChats && l.reuse == null && !l.sessions.some((s) => s.live),
  );
  const listed = could.filter((l) => now - lastUsed(l, used) >= afterMs).sort((a, b) => lastUsed(a, used) - lastUsed(b, used));
  return { listed, fresh: could.length - listed.length };
}

interface Props {
  lanes: Lane[];
  now: number;
  onClose: () => void;
  /** Called with what was done, for the window's toast. */
  onDone: (message: string, wrong?: boolean) => void;
}

export function CleanUpListDialog({ lanes, now, onClose, onDone }: Props) {
  const [after, setAfter] = useState(WAITS[3].ms);
  // When it opened: rows don't come and go as the clock moves.
  const [at] = useState(now);
  // What the check says of each, by lane id, or why it couldn't be asked.
  const [plans, setPlans] = useState<Record<string, Removal | string>>({});
  // When each was last used as its check found, which can take one off the list.
  const used = useMemo(() => {
    const at: Record<string, number> = {};
    for (const [id, p] of Object.entries(plans)) if (typeof p === 'object' && p.used != null) at[id] = p.used;
    return at;
  }, [plans]);
  const { listed, fresh } = useMemo(() => cleanUpCandidates(lanes, at, after, used), [lanes, at, after, used]);
  // The ones asked about already: each once, whatever the wait.
  const asked = useRef(new Set<string>());
  // Ticks taken off: the rest that can go are ticked.
  const [unticked, setUnticked] = useState<Set<string>>(() => new Set());
  const [removing, setRemoving] = useState(false);
  const [failed, setFailed] = useState<{ lane: Lane; why: string }[] | null>(null);
  const [deleting, setDeleting] = useState<Lane | null>(null);

  // One at a time, oldest first: each reads git, and may look through ignored folders that hold
  // many thousands of files.
  const ids = listed.map((l) => l.id).join('\n');
  useEffect(() => {
    let stop = false;
    void (async () => {
      for (const id of ids.split('\n').filter(Boolean)) {
        if (stop) return;
        if (asked.current.has(id)) continue;
        asked.current.add(id);
        const r = await removeWorktree(id, true).catch((e: unknown) => errorText(e));
        setPlans((p) => ({ ...p, [id]: r }));
      }
    })();
    return () => {
      stop = true;
    };
  }, [ids]);

  const canGo = (l: Lane) => {
    const plan = plans[l.id];
    return typeof plan === 'object' && plan.removed;
  };
  const chosen = listed.filter((l) => canGo(l) && !unticked.has(l.id));
  const toggle = (id: string) =>
    setUnticked((s) => {
      const next = new Set(s);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  const run = async () => {
    setRemoving(true);
    // One after another: two of a repo's teardowns at once could trip over each other.
    const out: (Removal | null)[] = [];
    const notDone: { lane: Lane; why: string }[] = [];
    for (const l of chosen) {
      try {
        const r = await removeWorktree(l.id, false);
        out.push(r);
        if (!r.removed) notDone.push({ lane: l, why: r.message });
      } catch (e) {
        out.push(null);
        notDone.push({ lane: l, why: errorText(e) });
      }
    }
    setRemoving(false);
    const said = cleanedSummary(chosen, out);
    // The one picked says itself why it stayed.
    if (said) onDone(said, notDone.length === chosen.length);
    if (notDone.length === 0) {
      onClose();
      return;
    }
    setFailed(notDone);
  };

  if (deleting) {
    // Back to the list once it's done: the worktree it deleted leaves the board, and the list.
    return <DeleteWorktreeDialog lane={deleting} onClose={() => setDeleting(null)} onDone={onDone} />;
  }

  const row = (l: Lane) => {
    const plan = plans[l.id];
    const name = (
      <span className="ca-idle-title">
        {l.callsign}
        {l.branch && <span className="ca-cleanup-branch"> · {l.branch}</span>}
      </span>
    );
    const usedAgo = `Last used ${agoPhrase(lastUsed(l, used), at)}`;
    if (typeof plan === 'object' && plan.removed) {
      return (
        <label className="ca-idle-row" title={l.path}>
          <CheckBox checked={!unticked.has(l.id)} disabled={removing} onChange={() => toggle(l.id)} />
          <span className="ca-idle-text">
            {name}
            <span className="ca-idle-why">
              {usedAgo} · {plan.message}
            </span>
          </span>
        </label>
      );
    }
    const del = deleteItem(l, setDeleting);
    let why: React.ReactNode;
    if (plan === undefined) why = <span className="ca-idle-why">{usedAgo} · Checking…</span>;
    else if (typeof plan === 'string') why = <span className="ca-idle-why is-alert">{plan}</span>;
    else why = <span className="ca-idle-why">{`${usedAgo} · ${plan.message}`}</span>;
    return (
      <div className="ca-idle-row is-kept" title={l.path}>
        <Icon name="folder" size={14} />
        <span className="ca-idle-text">
          {name}
          {why}
          {typeof plan === 'object' && plan.lost && <WorktreeLost lost={plan.lost} />}
        </span>
        {del && plan !== undefined && (
          <Button variant="ghost" size="sm" className="ca-idle-does" disabled={removing} onClick={del.run}>
            Delete…
          </Button>
        )}
      </div>
    );
  };

  let body: React.ReactNode;
  if (failed) {
    body = (
      <>
        <p className="ca-idle-note">Not removed:</p>
        <ul className="ca-idle-list">
          {failed.map(({ lane, why }) => (
            <li key={lane.id} className="ca-idle-row is-static">
              <Icon name="alert" size={14} />
              <span className="ca-idle-text">
                <span className="ca-idle-title">{lane.callsign}</span>
                <span className="ca-idle-why">{why}</span>
              </span>
            </li>
          ))}
        </ul>
      </>
    );
  } else {
    body = (
      <>
        {listed.length === 0 ? (
          <p className="ca-empty">No worktree has gone unused that long.</p>
        ) : (
          <ul className="ca-idle-list" aria-label="Worktrees">
            {listed.map((l) => (
              <li key={l.id}>{row(l)}</li>
            ))}
          </ul>
        )}
        {fresh > 0 && <p className="ca-idle-note">{fresh === 1 ? '1 other worktree was' : `${fresh} other worktrees were`} used more recently.</p>}
      </>
    );
  }

  const ready = listed.filter(canGo).length;
  return (
    <Dialog
      className="ca-idle ca-cleanup-list-dialog"
      title="Clean up worktrees"
      lede="Worktrees nothing happened in for a while. Ticked ones have nothing in them to lose: removing one takes its folder, through the repo’s own WorktreeRemove hook where it has one, and its branch where its work is merged. One with work only it has names it, for you to push or finish first, or to throw away with Delete. Neither can be undone."
      busy={removing}
      onClose={onClose}
      aside={<span className="ca-idle-count">{!failed && ready > 0 ? `${chosen.length} of ${ready} ticked` : ''}</span>}
      foot={
        failed ? (
          <Button variant="primary" size="sm" onClick={onClose}>
            Done
          </Button>
        ) : (
          <>
            <Button variant="ghost" size="sm" onClick={onClose} disabled={removing}>
              Cancel
            </Button>
            <Button variant="primary" size="sm" onClick={() => void run()} disabled={removing || chosen.length === 0}>
              {removing ? 'Removing…' : `Remove ${count(chosen.length, 'worktree')}`}
            </Button>
          </>
        )
      }
    >
      {!failed && (
        <div className="ca-idle-wait">
          <span>Unused for at least</span>
          <Seg label="Unused for at least" options={WAITS.map((w) => ({ id: w.ms, label: w.label }))} value={after} disabled={removing} onPick={setAfter} />
        </div>
      )}
      <div className="ca-dialog-body">{body}</div>
    </Dialog>
  );
}
