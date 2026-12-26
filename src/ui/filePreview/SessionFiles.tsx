// A session's files in its panel: what it presented (`codealong present`, its harness's own way),
// asked of its machine as the panel opens and again as the session goes on, the preview they and
// every file its conversation names open in, and the header's chip that opens it on the list.

import { useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { sessionFiles, type FilesFrom } from '../../api';
import { heardOf } from '../../fileLooks';
import { presentedWords } from '../../filePreview';
import type { SessionFiles, TeammateTag } from '../../types';
import { Chip, Icon } from '../primitives';
import { FilePreview } from './FilePreview';
import { FilesHereContext, type FilesDevice, type FilesHere, type PreviewAsk } from './filesHere';

/** How long after a session last moved its files are asked for again: a turn moves it often. */
const SETTLES_MS = 1500;

/** All the session `key` presented, asked again once `moved` (when it last did anything) settles;
 *  null for none asked for, or none heard. */
function usePresented(from: FilesFrom, moved: number, online: boolean): SessionFiles | null {
  const [said, setSaid] = useState<{ key: string; files: SessionFiles } | null>(null);
  const { key } = from;
  const known = said?.key === key;
  useEffect(() => {
    if (!key || !online) return;
    let live = true;
    const id = window.setTimeout(
      () => {
        sessionFiles(key).then(
          (files) => {
            if (!live) return;
            heardOf(from, files.bundles);
            // Kept as it is where nothing changed, so what shows it doesn't draw again.
            setSaid((was) => (was?.key === key && JSON.stringify(was.files) === JSON.stringify(files) ? was : { key, files }));
          },
          // A machine from before it could say, or a record that doesn't read: the conversation
          // still shows its cards, and there's just no list of them. A teammate's that isn't shared
          // with its files shows none, which its conversation says of each.
          () => {},
        );
      },
      known ? SETTLES_MS : 0,
    );
    return () => {
      live = false;
      window.clearTimeout(id);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- `from` is derived from `key` and only updates the heardOf cache; re-fetching follows `key`, `moved` and `online`
  }, [key, moved, online]);
  return known ? said.files : null;
}

interface SessionFilesHostProps {
  sessionKey: string;
  /** The machine it's on, when that's another of yours. */
  device: FilesDevice | null | undefined;
  /** The folders it works in, for the paths it writes from one: its own, then its worktree. */
  folder: string;
  worktree: string;
  moved: number;
  /** Whose it is, when it's a teammate's: its files show once their computer says it shares them.
   *  One shared without them, or by a computer from before they could be, has none here. */
  teammate?: Pick<TeammateTag, 'name' | 'offline'>;
  children: ReactNode;
}

/** The files of the session a panel shows, for all that's in it. */
export function SessionFilesHost({ sessionKey, device: on, folder, worktree, moved, teammate, children }: SessionFilesHostProps) {
  const { name, offline } = teammate ?? {};
  // Their computer goes by their name, where one of yours goes by its own, and has no card: it's none
  // of yours.
  const theirs = useMemo<FilesDevice | null>(() => (name ? { name, short: '', color: 'gray', online: !offline, lastSeen: null } : null), [name, offline]);
  const device = theirs ?? on ?? null;
  const from = useMemo<FilesFrom>(() => ({ key: sessionKey, away: !!device, roots: device ? [] : [...new Set([folder, worktree].filter(Boolean))] }), [sessionKey, device !== null, folder, worktree]); // eslint-disable-line react-hooks/exhaustive-deps -- only whether a device exists matters, not its object identity
  const presented = usePresented(from, moved, device?.online ?? true);
  // Each opening is a preview of its own, one right after another closed too.
  const opens = useRef(0);
  const [asked, setAsked] = useState<{ ask: PreviewAsk; key: string; nth: number } | null>(null);
  const here = useMemo<FilesHere>(() => ({ from, device, presented, open: (ask) => setAsked({ ask, key: sessionKey, nth: ++opens.current }) }), [from, device, presented, sessionKey]);
  return (
    <FilesHereContext.Provider value={theirs && !presented ? null : here}>
      {children}
      {asked?.key === sessionKey && <FilePreview key={asked.nth} ask={asked.ask} from={from} device={device} presented={presented} onClose={() => setAsked(null)} />}
    </FilesHereContext.Provider>
  );
}

/** How many files and folders the session presented, in its header: a click opens the preview on
 *  its list. None where it presented none; files it only wrote about aren't counted. */
export function FilesChip() {
  const here = useContext(FilesHereContext);
  const bundles = here?.presented?.bundles ?? [];
  const words = presentedWords(bundles);
  // The latest is what you'd look for; the list has the rest.
  const latest = bundles.filter((b) => b.files.length > 0).pop();
  if (!here || !words || !latest) return null;
  const first = latest.files[0];
  return (
    <Chip className="ca-fileschip" title="Files this session showed you" does="look through them" act={() => here.open({ at: { cursor: latest.cursor, n: latest.n, path: first.path }, entry: first, side: true })}>
      <Icon name="paperclip" size={12} />
      {words}
    </Chip>
  );
}
