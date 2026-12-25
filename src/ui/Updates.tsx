// Automatic updates in the windows (src-tauri/src/updates.rs): the sidebar's Restart to update,
// once a newer version is in place, or in Codealong Dev its Switch, once a relaunch kept a new build
// aside (held.rs), or its Update, once origin/main has commits the build hasn't; and the Updates
// field in Settings › General.
import { useEffect, useState } from 'react';
import { devUpdateTask } from '../agentTasks';
import { askAgent, checkForUpdates, onUpdateStatus, restartToUpdate, switchBuild, updateStatus, windowLabel, windowToast } from '../api';
import { agoPhrase } from '../format';
import { errorText } from '../report';
import type { Config, DevBehind, HeldBuild, UpdateView } from '../types';
import { Button, CheckBox, Icon } from './primitives';

/** Where updates stand, kept current; `null` until the app has said (and outside it). */
export function useUpdates(): UpdateView | null {
  const [view, setView] = useState<UpdateView | null>(null);
  useEffect(() => {
    let live = true;
    void updateStatus()
      .then((v) => {
        if (live && v) setView(v);
      })
      // Where updates stand comes again with the next check, which the app pushes.
      .catch(() => {});
    const off = onUpdateStatus(setView);
    return () => {
      live = false;
      off();
    };
  }, []);
  return view;
}

/** What a development build's Update says, and its tooltip. */
export function devUpdateWords(b: DevBehind): { label: string; title: string } {
  const n = b.commits === 1 ? '1 new commit' : `${b.commits} new commits`;
  return { label: `Update: ${n}`, title: `origin/main has ${n} since this build of Codealong Dev (${b.built.slice(0, 8)}): an agent pulls them and relaunches it` };
}

/** A development build's place behind origin/main, when it's a development build that is. */
function devBehind(view: UpdateView | null): DevBehind | null {
  return view?.state === 'off' ? (view.behind ?? null) : null;
}

/** The build a relaunch kept aside for a development build to switch to (held.rs). */
export function heldBuild(view: UpdateView | null): HeldBuild | null {
  return view?.state === 'off' ? (view.held ?? null) : null;
}

/** What the sidebar's Switch says, and its tooltip. */
export function switchWords(held: HeldBuild): { label: string; title: string } {
  const from = `${held.commit.slice(0, 8)}${held.clean ? '' : ' with uncommitted changes'}`;
  return {
    label: 'New build ready · Switch',
    title: `A relaunch built Codealong Dev from ${from} and kept it aside (Hold new builds): Switch quits Codealong and opens it. When its engine changed, Codealong's server switches over too, which can take minutes on a busy Mac.`,
  };
}

/** A toast in this window, when there's one to show it in. */
function toastHere(text: string, wrong = true) {
  const here = windowLabel();
  // A toast that can't be shown has nowhere else to go; the button is still there to try again.
  if (here) windowToast(here, { text, wrong }).catch(() => {});
}

/** Restart to update, and a toast in this window when the update it kept couldn't go in: a
 *  password asked for and not given (updates.rs `restart`). */
function restart() {
  restartToUpdate().catch((e: unknown) => toastHere(errorText(e)));
}

/** Switch to the build kept aside: the app is quit a moment later, or once a build under way
 *  elsewhere lets relaunch.sh go on, so a toast says what's coming. */
function switchToHeld() {
  switchBuild().then(
    () => toastHere('Switching: Codealong quits and opens the new build in a moment.', false),
    (e: unknown) => toastHere(errorText(e)),
  );
}

/** Above the foot of the sidebar: Restart to update once a newer version is in place (the next
 *  launch runs it anyway; this is for now) or downloaded (which waits for this), or in Codealong
 *  Dev, Switch once a relaunch kept a new build aside (held.rs), else Update once origin/main has
 *  commits the build hasn't, which opens the quick panel on a session that pulls them and
 *  relaunches it (agentTasks.ts `devUpdateTask`). */
export function SidebarUpdate({ compact }: { compact?: boolean }) {
  const view = useUpdates();
  const held = heldBuild(view);
  if (held) {
    const { label, title } = switchWords(held);
    return compact ? (
      <button type="button" className="ca-rail-btn is-update" aria-label={label} title={title} onClick={switchToHeld}>
        <Icon name="refresh" size={18} />
        <span className="ca-rail-badge is-ink" aria-hidden="true" />
      </button>
    ) : (
      <button type="button" className="ca-side-update" title={title} onClick={switchToHeld}>
        <Icon name="refresh" size={14} />
        <span>{label}</span>
      </button>
    );
  }
  const behind = devBehind(view);
  if (behind) {
    const { label, title } = devUpdateWords(behind);
    const update = () => void askAgent(devUpdateTask(behind));
    return compact ? (
      <button type="button" className="ca-rail-btn is-update" aria-label={label} title={title} onClick={update}>
        <Icon name="refresh" size={18} />
        <span className="ca-rail-badge is-ink" aria-hidden="true" />
      </button>
    ) : (
      <button type="button" className="ca-side-update" title={title} onClick={update}>
        <Icon name="refresh" size={14} />
        <span>{label}</span>
      </button>
    );
  }
  if (view?.state !== 'ready') return null;
  // In the collapsed sidebar: its icon alone, marked.
  if (compact) {
    return (
      <button type="button" className="ca-rail-btn is-update" aria-label={`Restart to update to ${view.version}`} title={`Restart to update to ${view.version}`} onClick={restart}>
        <Icon name="refresh" size={18} />
        <span className="ca-rail-badge is-ink" aria-hidden="true" />
      </button>
    );
  }
  return (
    <button type="button" className="ca-side-update" title={view.notes ?? `Codealong ${view.version} is ready`} onClick={restart}>
      <Icon name="refresh" size={14} />
      <span>Restart to update to {view.version}</span>
    </button>
  );
}

/** What Settings says about updates. */
export function updateSays(view: UpdateView, now: number): string {
  switch (view.state) {
    case 'off':
      if (view.held) return `This is a development build. A relaunch built a newer one, from ${view.held.commit.slice(0, 8)}${view.held.clean ? '' : ' with uncommitted changes'}, and kept it aside: Switch quits Codealong and opens it.`;
      return view.behind
        ? `This is a development build, from ${view.behind.built.slice(0, 8)}. origin/main has ${view.behind.commits === 1 ? '1 commit' : `${view.behind.commits} commits`} since: Update has an agent pull them and relaunch it.`
        : 'This is a development build, which never updates itself.';
    case 'idle':
      return 'Codealong looks for a newer version a couple of minutes after it opens, then every six hours.';
    case 'checking':
      return 'Looking for a newer version…';
    case 'upToDate':
      return `Up to date. Checked ${agoPhrase(view.checkedAt, now)}.`;
    case 'installing':
      return `Getting Codealong ${view.version}…`;
    case 'ready':
      return `${view.inPlace ? `Codealong ${view.version} starts when you restart it` : `Codealong ${view.version} is downloaded: Restart to update installs it`}${view.notes ? `. What's new: ${view.notes}` : '.'}`;
    case 'failed':
      return view.error;
  }
}

/** Where updates stand once the check under way is done. The app marks a check as under way
 *  before it asks a window to say how it goes (updates.rs `check_soon`), so what's read here
 *  isn't the last check's outcome. */
export function untilChecked(): Promise<UpdateView> {
  return new Promise((resolve, reject) => {
    const settle = (view: UpdateView) => {
      if (view.state === 'checking' || view.state === 'installing') return;
      off();
      resolve(view);
    };
    // Read once the outcome can be heard, or one that came in between would be missed.
    const off = onUpdateStatus(settle, () => {
      updateStatus().then(
        (view) => view && settle(view),
        (e: unknown) => {
          off();
          reject(e);
        },
      );
    });
  });
}

/** What the toast says once the app menu's Check for updates… is done. */
export function checkedSays(view: UpdateView, now: number): string {
  switch (view.state) {
    case 'upToDate':
      return `Codealong ${view.current} is the latest version.`;
    case 'ready':
      return `Codealong ${view.version} is ready: restart to update from the sidebar.`;
    default:
      return updateSays(view, now);
  }
}

/** `[updates]` as the settings have it, or as a file without the table reads. */
function updatesOf(cfg: Config): NonNullable<Config['updates']> {
  return cfg.updates ?? { check: true, hold: false };
}

/** Settings › General: this copy's version, how updates stand, whether to look by itself, and in
 *  Codealong Dev whether a relaunch holds its new build for Switch. */
export function UpdatesFields({ cfg, onSave, now }: { cfg: Config; onSave: (next: Config) => void; now: number }) {
  const view = useUpdates();
  if (!view) return null;
  const busy = view.state === 'checking' || view.state === 'installing';
  return (
    <>
      <div className="ca-field">
        <span>Version</span>
        <div className="ca-settings-version">
          <span>Codealong {view.current}</span>
          {view.state === 'ready' ? (
            <Button size="sm" icon="refresh" onClick={restart}>
              Restart to update
            </Button>
          ) : view.state === 'off' && view.held ? (
            <Button size="sm" icon="refresh" title={switchWords(view.held).title} onClick={switchToHeld}>
              Switch
            </Button>
          ) : view.state === 'off' && view.behind ? (
            <Button size="sm" icon="refresh" title={devUpdateWords(view.behind).title} onClick={() => void askAgent(devUpdateTask(view.behind as DevBehind))}>
              Update…
            </Button>
          ) : (
            view.state !== 'off' && (
              <Button size="sm" disabled={busy} onClick={() => void checkForUpdates()}>
                Check now
              </Button>
            )
          )}
        </div>
        <small role="status">{updateSays(view, now)}</small>
      </div>
      <label className="ca-field ca-settings-check">
        <CheckBox checked={cfg.updates?.check ?? true} onChange={(on) => onSave({ ...cfg, updates: { ...updatesOf(cfg), check: on } })} />
        <span>Look for updates by itself</span>
        <small>A newer version is put in place for the next launch, and the sidebar offers to restart. The app menu's Check for updates… works either way. With this on, the usage bar also marks an account whose command line is out of date. A check tells codealong.com this copy's version and platform, which is how copies in use are counted; your IP address isn't kept.</small>
      </label>
      {view.state === 'off' && (
        <label className="ca-field ca-settings-check">
          <CheckBox checked={cfg.updates?.hold ?? false} onChange={(on) => onSave({ ...cfg, updates: { ...updatesOf(cfg), hold: on } })} />
          <span>Hold new builds</span>
          <small>While Codealong is open, a relaunch (scripts/relaunch.sh) builds the new copy but leaves this one running, and the sidebar offers New build ready · Switch for when it suits you. A build that changed the engine switches Codealong's server over as it opens, which can take minutes on a machine short of memory.</small>
        </label>
      )}
    </>
  );
}
