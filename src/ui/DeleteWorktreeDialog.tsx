// Delete worktree…, from a worktree's right-click menu or File › Clean up worktrees…: the way past
// Clean up's check, for work you mean to throw away. It names what only the worktree has (its
// uncommitted files and its commits on no remote, as its device reads them in a dry run) and what
// would run, and deletes nothing until asked: then the folder goes, forced, through the repo's own
// WorktreeRemove hook first where it has one, and its branch with `git branch -D` (the engine's
// cleanup.rs `discard`). Its device refuses a main checkout, a reusable worktree and one a session
// runs in, and one that changed since the dialog read it, which it says.

import { useEffect, useState } from 'react';
import { deleteWorktree, type Removal } from '../api';
import { count } from '../format';
import { errorText } from '../report';
import type { Lane, Lost } from '../types';
import { Button, Dialog, Icon } from './primitives';

/** What only a worktree has, by name: its uncommitted files and its commits on no remote, the
 *  first few of each, and how many more. Clean up's lists show it for one they keep. */
export function WorktreeLost({ lost }: { lost: Lost }) {
  const more = (all: number, named: number) => all > named && <li className="ca-lost-more">and {count(all - named, 'more')}</li>;
  return (
    <div className="ca-lost">
      {lost.fileCount > 0 && (
        <section>
          <h4 className="ca-lost-head">{count(lost.fileCount, 'uncommitted file')}</h4>
          <ul className="ca-lost-list">
            {lost.files.map((f) => (
              <li key={f}>
                <code className="ca-lost-file">{f}</code>
              </li>
            ))}
            {more(lost.fileCount, lost.files.length)}
          </ul>
        </section>
      )}
      {lost.commitCount > 0 && (
        <section>
          <h4 className="ca-lost-head">{count(lost.commitCount, 'commit')} on no remote</h4>
          <ul className="ca-lost-list">
            {lost.commits.map((c, i) => (
              <li key={`${i}-${c}`} className="ca-lost-commit">
                {c}
              </li>
            ))}
            {more(lost.commitCount, lost.commits.length)}
          </ul>
        </section>
      )}
    </div>
  );
}

interface Props {
  lane: Lane;
  onClose: () => void;
  /** Called with what was done, for the window's toast. */
  onDone: (message: string, wrong?: boolean) => void;
}

export function DeleteWorktreeDialog({ lane, onClose, onDone }: Props) {
  // What it would lose and run, as its device says, or why that couldn't be asked.
  const [plan, setPlan] = useState<Removal | string | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    deleteWorktree(lane.id, true).then(
      (r) => live && setPlan(r),
      (e: unknown) => live && setPlan(errorText(e)),
    );
    return () => {
      live = false;
    };
  }, [lane.id]);

  const ready = typeof plan === 'object' && plan?.removed && plan.lost ? plan : null;

  const run = async () => {
    if (!ready?.lost) return;
    setDeleting(true);
    try {
      const r = await deleteWorktree(lane.id, false, ready.lost.stamp);
      if (r.removed) {
        onDone(r.message, r.noted);
        onClose();
        return;
      }
      setFailed(r.message);
    } catch (e) {
      setFailed(errorText(e));
    } finally {
      setDeleting(false);
    }
  };

  let body: React.ReactNode;
  if (failed) {
    body = (
      <p className="ca-cleanup-row is-failed" role="alert">
        <Icon name="alert" size={14} />
        <span className="ca-cleanup-why is-alert">{failed}</span>
      </p>
    );
  } else if (plan === null) {
    body = <p className="ca-cleanup-why">Checking what’s in it…</p>;
  } else if (typeof plan === 'string') {
    body = <p className="ca-cleanup-why is-alert">{plan}</p>;
  } else {
    body = (
      <>
        <p className={plan.removed ? 'ca-cleanup-why' : 'ca-cleanup-why is-alert'}>{plan.message}</p>
        {plan.removed && plan.lost && <WorktreeLost lost={plan.lost} />}
        {plan.steps.length > 0 && (
          <div className="ca-cleanup-text">
            {plan.steps.map((step) => (
              <code key={step} className="ca-cleanup-step">
                {step}
              </code>
            ))}
          </div>
        )}
      </>
    );
  }

  return (
    <Dialog
      className="ca-cleanup ca-delete-worktree"
      title={`Delete ${lane.callsign}`}
      lede={`Deletes the worktree’s folder${lane.branch ? ` and its branch, ${lane.branch},` : ''} with what’s in them that no remote has: the files and commits below are gone for good. Files git ignores, such as dependencies and env files, go too. This can’t be undone.`}
      busy={deleting}
      onClose={onClose}
      foot={
        failed ? (
          <Button variant="primary" size="sm" onClick={onClose}>
            Done
          </Button>
        ) : (
          <>
            <Button variant="ghost" size="sm" onClick={onClose} disabled={deleting}>
              Cancel
            </Button>
            <Button variant="primary" size="sm" onClick={() => void run()} disabled={deleting || !ready}>
              {deleting ? 'Deleting…' : 'Delete worktree'}
            </Button>
          </>
        )
      }
    >
      <div className="ca-dialog-body ca-delete-body">{body}</div>
    </Dialog>
  );
}
