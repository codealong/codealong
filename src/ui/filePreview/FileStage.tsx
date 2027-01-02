// What the preview shows under its head: the file, or how it stands: on its way from another
// machine, waiting for you to say to show one macOS protects, on a machine that's away, gone, or
// of a kind Codealong can't show, each saying what still can be done. The files themselves are
// FileViews.tsx's, and a folder's FolderView.tsx's.

import { type ReactNode } from 'react';
import type { FilesFrom } from '../../api';
import { cantShow, comingWords, fileView, sizeWords, typeWord } from '../../filePreview';
import { agoPhrase } from '../../format';
import { keysIn } from '../../platform';
import type { FileAt, FileEntry, FolderTree } from '../../types';
import { Button, cx, Icon } from '../primitives';
import { useWindowFinder } from '../WindowFind';
import type { FilesDevice, PreviewAsk } from './filesHere';
import type { FileActs } from './FilePreview';
import { HtmlView, ImageView, MediaView, TextView } from './FileViews';
import { FolderView } from './FolderView';
import { PdfView } from './PdfView';
import type { ShownFile } from './useShownFile';

export interface StageProps {
  from: FilesFrom;
  device: FilesDevice | null;
  at: FileAt;
  name: string;
  file: ShownFile;
  /** You said to show it, where macOS protects it. */
  asked: boolean;
  line: number | null;
  poster?: string;
  /** Its place among the pictures the arrows turn through, from 0; -1 for none of them. */
  nth: number;
  of: number;
  acts: FileActs;
  /** What's typed in the filter of the folder shown. */
  filter: string;
  /** The filter has the keyboard as its folder shows: there's no list beside it for the arrows. */
  filterFirst: boolean;
  onFilter: (text: string) => void;
  onTurn: (by: 1 | -1) => void;
  onAsk: () => void;
  /** All that's under the folder shown, asked of its machine the first time. */
  onTree: () => Promise<FolderTree>;
  /** Opens one in the folder shown, by the way to it from there, with what's known of it. */
  onOpenIn: (way: string, entry?: FileEntry) => void;
  /** Opens a file named in the page shown. */
  onOpen: (ask: PreviewAsk) => void;
}

/** What's said of the file along the foot, and its kind's controls: at the end, or with some
 *  between, in the middle. */
export function Foot({ facts, middle, children }: { facts: ReactNode; middle?: ReactNode; children?: ReactNode }) {
  return (
    <footer className={cx('ca-fileview-foot', !middle && 'is-two')}>
      <div className="ca-fileview-facts">{facts}</div>
      {middle && <div>{middle}</div>}
      <div className="ca-fileview-ways">{children}</div>
    </footer>
  );
}

/** Opens the file's find, as ⌘F does. */
export function FindButton() {
  const finder = useWindowFinder();
  return <Button variant="ghost" size="sm" icon="search" aria-label="Find in the file" title={keysIn('Find in the file (⌘F)')} onClick={finder?.open} />;
}

export const factsOf = (name: string, entry: FileEntry | null, ...more: (string | null | undefined)[]) => [...more, typeWord(name), entry && sizeWords(entry.size)].filter(Boolean).join(' · ');

/** Something said in the file's place: why it isn't shown, and what can still be done. */
export function Note({ icon, title, children, acts, foot }: { icon: string; title: string; children: ReactNode; acts?: ReactNode; foot?: ReactNode }) {
  return (
    <>
      <div className="ca-fileview-stage is-note">
        <div className="ca-fileview-note" role="status">
          <Icon name={icon} size={26} stroke={1.5} />
          <h3>{title}</h3>
          <p>{children}</p>
          {acts && <div className="ca-fileview-acts">{acts}</div>}
        </div>
      </div>
      <Foot facts={foot} />
    </>
  );
}

/** The folder macOS protects that a path is in, as a person knows it. */
function protectedPlace(shown: string): string {
  const [top, first, second] = shown.split('/');
  if (top === '~') {
    if (first !== 'Library') return first;
    return second === 'Mobile Documents' ? 'iCloud Drive' : second === 'CloudStorage' ? 'a cloud folder' : 'another app’s folder';
  }
  return first === 'Volumes' && second ? second : 'a folder';
}

function Asks({ entry, device, onAsk }: { entry: FileEntry | null; device: FilesDevice | null; onAsk: () => void }) {
  const folder = entry?.kind === 'folder';
  const place = protectedPlace(entry?.shown ?? '');
  return (
    <Note
      icon="lock"
      title="macOS protects this folder"
      foot={entry && !folder ? factsOf(entry.name, entry) : null}
      acts={
        <Button size="sm" icon="eye" onClick={onAsk}>
          {folder ? 'Show folder' : 'Show file'}
        </Button>
      }
    >
      {device
        ? `It’s in ${place} on ${device.name}. Showing it may bring up a question from macOS on that machine’s screen, not this one.`
        : `It’s in ${place}. Showing it may bring up a question from macOS, asking whether Codealong may read that folder.`}
    </Note>
  );
}

function Away({ device, foot, onAgain }: { device: FilesDevice | null; foot: ReactNode; onAgain: () => void }) {
  const name = device?.name ?? 'That machine';
  return (
    <Note
      icon="device-desktop"
      title={`${name} is away`}
      foot={foot}
      acts={
        <Button size="sm" icon="refresh" onClick={onAgain}>
          Try again
        </Button>
      }
    >
      {device?.lastSeen ? `It was last here ${agoPhrase(device.lastSeen, Date.now())}. This shows as soon as it’s back.` : 'This shows as soon as it’s back.'}
    </Note>
  );
}

/** One on its way: how far along, over what of it shows already. */
function Coming({ device, got, size, poster, foot, onCancel }: { device: FilesDevice | null; got: number; size: number; poster?: string; foot: ReactNode; onCancel: () => void }) {
  return (
    <>
      <div className="ca-fileview-stage is-note">
        {poster && <img className="ca-fileview-coming" src={poster} alt="" />}
        <div className="ca-fileview-get" role="status">
          <b>Getting it from {device?.name ?? 'its machine'}</b>
          <div className="ca-fileview-bar" role="progressbar" aria-valuemin={0} aria-valuemax={size} aria-valuenow={got}>
            <i style={{ width: `${size ? Math.min(100, (got / size) * 100) : 0}%` }} />
          </div>
          <div className="ca-fileview-got">
            <span>{comingWords(got, size)}</span>
            <button type="button" className="ca-linkbtn" onClick={onCancel}>
              Cancel
            </button>
          </div>
        </div>
      </div>
      <Foot facts={foot} />
    </>
  );
}

/** One of a kind Codealong has no view for. */
export function CantShow({ name, entry, away, acts }: { name: string; entry: FileEntry | null; away: boolean; acts: FileActs }) {
  return (
    <Note
      icon="box"
      title={name}
      foot={factsOf(name, entry)}
      acts={
        <>
          <Button size="sm" icon="external" onClick={acts.open}>
            {away ? 'Open locally' : 'Open'}
          </Button>
          {away ? (
            <Button size="sm" icon="download" onClick={acts.save}>
              Save copy…
            </Button>
          ) : (
            <Button size="sm" icon="folder" onClick={acts.reveal}>
              Reveal in Finder
            </Button>
          )}
        </>
      }
    >
      Codealong can’t show {cantShow(name)}. {away ? 'Open a copy in an app on this machine.' : 'Open it in an app that can.'}
    </Note>
  );
}

export function FileStage(props: StageProps) {
  const { file, device, name, poster } = props;
  const { entry, stage } = file;
  const foot = entry?.kind === 'file' ? factsOf(name, entry) : null;
  switch (stage.kind) {
    case 'looking':
      return (
        <>
          <div className="ca-fileview-stage" aria-busy="true" />
          <Foot facts={foot} />
        </>
      );
    case 'asks':
      return <Asks entry={entry} device={device} onAsk={props.onAsk} />;
    case 'away':
      return <Away device={device} foot={foot} onAgain={file.again} />;
    case 'coming':
      return <Coming device={device} got={stage.got} size={stage.size} poster={poster} foot={foot} onCancel={file.cancel} />;
    case 'stopped':
      return (
        <Note
          icon="download"
          title={name}
          foot={foot}
          acts={
            <Button size="sm" icon="download" onClick={file.again}>
              Get it
            </Button>
          }
        >
          You stopped it on its way from {device?.name ?? 'its machine'}. It goes on from where it was.
        </Note>
      );
    case 'failed':
      return (
        <Note
          icon={stage.gone ? 'file' : 'alert'}
          title={stage.gone ? 'It’s gone' : 'Couldn’t show it'}
          foot={foot}
          acts={
            <Button size="sm" icon="refresh" onClick={file.again}>
              Try again
            </Button>
          }
        >
          {stage.why}
        </Note>
      );
    case 'folder':
      return <FolderView {...props} list={stage.list} />;
    case 'file':
      return <Shown {...props} path={stage.path} />;
  }
}

/** The file, in its kind's view. */
function Shown(props: StageProps & { path: string | null }) {
  const { path, name, file, from, acts } = props;
  const view = fileView(name);
  if (view === 'pdf') return <PdfView {...props} path={path} />;
  if (view === 'binary' || path === null) return <CantShow name={name} entry={file.entry} away={from.away} acts={acts} />;
  if (view === 'image') return <ImageView {...props} path={path} />;
  if (view === 'video' || view === 'audio') return <MediaView {...props} path={path} kind={view} />;
  if (view === 'html') return <HtmlView {...props} path={path} />;
  return <TextView {...props} path={path} markdown={view === 'markdown'} />;
}
