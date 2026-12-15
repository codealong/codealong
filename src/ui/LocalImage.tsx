// An inline local image written in Markdown (`![alt](/abs/path.png)` or `![alt](file:///…)`),
// served through `codealong-file://` (sentfiles.rs) with the same privacy and existence checks as
// SentFiles.tsx: macOS-protected folders wait for a click, missing images say so cleanly, a click
// opens the image in Preview, and ResizeObserver keeps the conversation scrolled in place. One a
// session on another machine shows comes from there (awayPictures.ts) and shows as a kept image;
// until it has, or where it can't be asked for, it's named as on the session's machine.

import { useContext, useRef, useState } from 'react';
import { sentFileUrl } from '../api';
import { useSentState } from '../filePaths';
import { useAwayPicture } from './awayPictures';
import { ImagesFrom, KeptImage } from './DescriptionEditor';
import { FileWhy, useFileActions } from './fileActions';
import { Button, Icon } from './primitives';
import { useGrowsThread } from './SentFiles';

function fileName(path: string): string {
  const cut = Math.max(path.lastIndexOf('/'), path.lastIndexOf('\\'));
  return path.slice(cut + 1) || path;
}

export function LocalImage({ path, alt }: { path: string; alt: string }) {
  const away = useContext(ImagesFrom);
  const state = useSentState(away ? null : path);
  const [asked, setAsked] = useState(false);
  const [failed, setFailed] = useState(false);
  const f = useFileActions({ path, line: null }, 'file');
  const root = useRef<HTMLDivElement>(null);
  useGrowsThread(root);

  const label = alt.trim() || fileName(path);

  if (away) return <AwayImage path={path} alt={alt} label={label} />;

  if (state === null) return null;

  if (state === 'gone' || failed) {
    return (
      <span className="ca-desc-noimg" title={path}>
        <Icon name="photo" size={13} />
        <span>{label} · not on this machine</span>
      </span>
    );
  }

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
    </div>
  );
}

/** A picture a session on another machine shows: named as on that machine until it has come
 *  from there, then shown as a kept image is, its caption under it as here; one that didn't come
 *  says why, and can be asked for again. */
function AwayImage({ path, alt, label }: { path: string; alt: string; label: string }) {
  const { picture, again } = useAwayPicture(path);
  if (picture.kind === 'here') return <AwayFigure name={picture.name} alt={alt} />;
  const why = picture.kind === 'failed' ? picture.why : null;
  return (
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
  );
}

/** The copy kept here of a picture from another machine (`name`, in the images folder). */
function AwayFigure({ name, alt }: { name: string; alt: string }) {
  const root = useRef<HTMLDivElement>(null);
  useGrowsThread(root);
  return (
    <div className="ca-md-img" ref={root}>
      <figure className="ca-md-img-fig">
        <KeptImage name={name} alt={alt} />
        {alt.trim() && <figcaption className="ca-md-img-cap">{alt.trim()}</figcaption>}
      </figure>
    </div>
  );
}
