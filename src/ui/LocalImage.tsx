// A picture written in Markdown (`![alt](/abs/path.png)`, `![alt](file:///…)`, or from the folder a
// page or a session works in, `![alt](img/plan.png)`), in place where it's written: loaded through
// `codealong-file://` (sentfiles.rs) with the same privacy and existence checks as SentFiles.tsx.
// One in a folder macOS protects waits for a click, one that's missing says so, a click opens it in
// the file preview, and a ResizeObserver keeps the conversation scrolled in place. One a session on
// another machine shows comes from there (awayPictures.ts) and shows as a kept image; until it has,
// or where it can't be asked for, it's named as on the session's machine.

import { useContext, useState, type ReactNode } from 'react';
import { imageUrl, sentFileUrl } from '../api';
import { shortOf } from '../devices';
import { isFullPath, useSentState } from '../filePaths';
import { isTeammateKey, pictureFrom } from '../teammates';
import { PicturesFrom, useAwayPicture } from './awayPictures';
import { ImagesFrom } from './DescriptionEditor';
import { FileWhy, useNamedFileActions } from './fileActions';
import { Thumb } from './filePreview/FileBits';
import { FilesHereContext, useFilesFrom, useNamedFile, type NamedFile } from './filePreview/filesHere';
import { Button, Icon } from './primitives';
import { useGrowsThread } from './SentFiles';

function fileName(path: string): string {
  const cut = Math.max(path.lastIndexOf('/'), path.lastIndexOf('\\'));
  return path.slice(cut + 1) || path;
}

/** The pictures in a session's conversation, asked of the machine it's on: none for one here, and a
 *  teammate's only once their computer says it shares its files (SessionFiles.tsx). */
export function PicturesOf({ session, children }: { session: string; children: ReactNode }) {
  const files = useContext(FilesHereContext);
  const from = pictureFrom(session);
  return (
    <ImagesFrom.Provider value={from}>
      <PicturesFrom.Provider value={from && (files || !isTeammateKey(session)) ? session : null}>{children}</PicturesFrom.Provider>
    </ImagesFrom.Provider>
  );
}

export function LocalImage({ path, alt }: { path: string; alt: string }) {
  const filesFrom = useFilesFrom();
  const away = useContext(ImagesFrom) ?? (filesFrom?.from.away ? shortOf(filesFrom.from.key ?? '') || 'away' : null);
  const label = alt.trim() || fileName(path);
  if (!isFullPath(path)) return <NamedImage path={path} alt={alt} label={label} />;
  return away ? <AwayImage path={path} alt={alt} label={label} /> : <HereImage path={path} alt={alt} label={label} file={{ at: { cursor: 0, n: 0, path }, kind: 'file', path, away: false }} />;
}

/** One written from a folder: found from the page or the session it's in. Until its machine has
 *  said it's there, and for one written where there's no folder to find it from (a PR's
 *  description), it's its words, with a photo as any other picture that can't show has. */
function NamedImage({ path, alt, label }: { path: string; alt: string; label: string }) {
  const file = useNamedFile(path);
  if (!file) {
    return (
      <span className="ca-md-imglink" title={path}>
        <Icon name="photo" size={12} />
        {label}
      </span>
    );
  }
  return file.away ? <BroughtImage file={file} alt={alt} /> : <HereImage path={file.path} alt={alt} label={label} file={file} />;
}

function Missing({ label, path }: { label: string; path: string }) {
  const filesFrom = useFilesFrom();
  const away = useContext(ImagesFrom) ?? (filesFrom?.from.away ? shortOf(filesFrom.from.key ?? '') || 'away' : null);
  return (
    <span className="ca-desc-noimg" title={path}>
      <Icon name="photo" size={13} />
      <span>
        {label} · {away ? 'on the session’s machine' : 'not on this machine'}
      </span>
    </span>
  );
}

function HereImage({ path, alt, label, file }: { path: string; alt: string; label: string; file: NamedFile }) {
  const state = useSentState(path);
  const [asked, setAsked] = useState(false);
  const [failed, setFailed] = useState(false);
  const f = useNamedFileActions(file, null);
  const root = useGrowsThread();

  if (state === null) return null;
  if (state === 'gone' || failed) return <Missing label={label} path={path} />;

  if (state === 'asksFirst' && !asked) {
    return (
      <div className="ca-md-img" ref={root}>
        <div className="ca-md-img-ask">
          <Button
            size="sm"
            icon="photo"
            title="macOS may ask you to let Codealong read this folder"
            onClick={(e) => {
              e.stopPropagation();
              setAsked(true);
            }}
          >
            Show image
          </Button>
          <span className="ca-md-img-cap">{label}</span>
        </div>
      </div>
    );
  }

  return (
    <div className="ca-md-img" ref={root}>
      <figure className="ca-md-img-fig">
        <button
          type="button"
          className="ca-desc-img"
          title={`Open ${path}`}
          onClick={(e) => {
            e.stopPropagation();
            f.open();
          }}
          onContextMenu={f.pictureMenu}
        >
          <img src={sentFileUrl(path, 0, asked)} alt={alt} draggable={false} onError={() => setFailed(true)} />
        </button>
        {alt.trim() && <figcaption className="ca-md-img-cap">{alt.trim()}</figcaption>}
      </figure>
      <FileWhy why={f.why} />
      {f.dialog}
    </div>
  );
}

/** One a page on another machine names, brought from there as a card's pictures are. */
function BroughtImage({ file, alt }: { file: NamedFile; alt: string }) {
  const from = useFilesFrom();
  const f = useNamedFileActions(file, null);
  const root = useGrowsThread();
  return (
    <div className="ca-md-img" ref={root}>
      <figure className="ca-md-img-fig">
        <button
          type="button"
          className="ca-desc-img"
          title={`Open ${file.path}`}
          onClick={(e) => {
            e.stopPropagation();
            f.open();
          }}
          onContextMenu={f.pictureMenu}
        >
          <Thumb from={from?.from ?? null} at={file.at} entry={file.entry ?? null} icon={20} className="is-whole" />
        </button>
        {alt.trim() && <figcaption className="ca-md-img-cap">{alt.trim()}</figcaption>}
      </figure>
      <FileWhy why={f.why} />
    </div>
  );
}

/** A picture a session on another machine shows: named as on that machine until it has come
 *  from there, then shown as a kept image is, its caption under it as here; one that didn't come
 *  says why, and can be asked for again. One block throughout, so the conversation hears what
 *  each change took or gave back. */
export function AwayImage({ path, alt, label }: { path: string; alt: string; label: string }) {
  const { picture, again } = useAwayPicture(path);
  const root = useGrowsThread();
  const file = useNamedFile(picture.kind === 'here' || picture.kind === 'none' ? path : null);
  const src = picture.kind === 'here' ? imageUrl(picture.name) : null;
  const f = useNamedFileActions(file, null, { poster: src ?? undefined });
  if (picture.kind === 'none' && file) return <BroughtImage file={file} alt={alt} />;
  const why = picture.kind === 'failed' ? picture.why : null;
  return (
    <div className="ca-md-img" ref={root}>
      {src ? (
        <figure className="ca-md-img-fig">
          <button
            type="button"
            className="ca-desc-img"
            title={`Open ${path}`}
            disabled={!file}
            onClick={(e) => {
              e.stopPropagation();
              f.open();
            }}
            onContextMenu={f.pictureMenu}
          >
            <img src={src} alt={alt} draggable={false} />
          </button>
          {alt.trim() && <figcaption className="ca-md-img-cap">{alt.trim()}</figcaption>}
        </figure>
      ) : (
        <span className="ca-desc-noimg" title={`${path}, on the session’s machine`}>
          <Icon name="photo" size={13} />
          <span>{why ? `${label} · ${why}` : `${label} · on the session’s machine`}</span>
          {why && (
            <button
              type="button"
              className="ca-linkbtn"
              onClick={(e) => {
                e.stopPropagation();
                again();
              }}
            >
              Try again
            </button>
          )}
        </span>
      )}
      <FileWhy why={f.why} />
    </div>
  );
}
