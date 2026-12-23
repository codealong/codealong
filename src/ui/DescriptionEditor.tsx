// A todo's description: text with attachments in it. It reads as Markdown, drawn as the prompt it
// starts a session with is in that session's conversation (Markdown.tsx `written`): headings,
// lists and code as such, its lines as typed, images in place and other files as chips. Click it
// to edit the text, where an image is an `![image](images/…)` line and a file a `[name](files/…)`
// line. Paste files or a screenshot, drop them from the Finder, or pick them with Attach, and they
// go in at the cursor. Changes save as you type.

import { createContext, Fragment, useContext, useEffect, useRef, useState, type ReactNode } from 'react';
import { copyImage, imageUrl, openAttachment, openUrl } from '../api';
import { showContextMenu } from '../contextMenu';
import { keptImageMenu } from '../menus';
import { filesToAttach, keepFiles, useFileDrop } from '../attachInput';
import { attachmentsIn, inlines, insertAttachments, oneLine, pieces, withoutAttachment } from '../todos';
import { fencedParts, plainOf } from '../threadFind';
import { prLabel, prRefOf } from '../prLinks';
import type { Attachment } from '../types';
import { isTeammateKey } from '../teammates';
import { FileWhy } from './fileActions';
import { AwayImage } from './LocalImage';
import { Markdown } from './Markdown';
import { cx, Icon } from './primitives';
import { PrLink } from './PrLink';
import { errorText } from '../report';
import { cmd, keysIn } from '../platform';

const open = (path: string) => void openAttachment(path);

/** A kept file in text: its name, and a click opens it. */
export function FileChip({ name, path, onRemove }: { name: string; path: string; onRemove?: () => void }) {
  return (
    <span className="ca-filechip">
      <button
        type="button"
        className="ca-filechip-open"
        title={`Open ${name}`}
        onMouseDown={(e) => e.preventDefault()}
        onClick={(e) => {
          e.stopPropagation();
          open(path);
        }}
      >
        <Icon name="paperclip" size={12} />
        <span>{name}</span>
      </button>
      {onRemove && (
        <button type="button" className="ca-filechip-x" aria-label={`Remove ${name}`} title="Remove" onMouseDown={(e) => e.preventDefault()} onClick={onRemove}>
          <Icon name="x" size={10} stroke={2.25} />
        </button>
      )}
    </span>
  );
}

/** A web link in text, which opens in the browser. A PR's reads as GitHub shortens it, and
 *  hovering it shows the PR (PrLink.tsx). */
function TextLink({ url }: { url: string }) {
  const pr = prRefOf(url);
  if (pr) {
    return (
      <PrLink url={url} pr={pr}>
        {prLabel(pr)}
      </PrLink>
    );
  }
  return (
    <a
      href={url}
      onClick={(e) => {
        e.preventDefault();
        e.stopPropagation();
        void openUrl(url);
      }}
    >
      {url}
    </a>
  );
}

/** Text with its web links and kept files clickable: links open in the browser, files where
 *  they open. */
function InlineText({ text }: { text: string }) {
  return (
    <>
      {inlines(text).map((part, i) =>
        part.kind === 'url' ? (
          <TextLink key={i} url={part.url} />
        ) : part.kind === 'file' ? (
          <FileChip key={i} name={part.name} path={part.path} />
        ) : (
          <Fragment key={i}>{part.text}</Fragment>
        ),
      )}
    </>
  );
}

/** What a text has attached: images as thumbnails, other files as chips. Click one to open it;
 *  × takes it out of the text. */
export function AttachmentStrip({ items, onRemove }: { items: Attachment[]; onRemove?: (a: Attachment) => void }) {
  if (items.length === 0) return null;
  return (
    <div className="ca-imgstrip">
      {items.map((a) =>
        a.kind === 'image' ? (
          <span key={a.path} className="ca-imgthumb">
            <button type="button" className="ca-imgthumb-open" title="Open in Preview" onMouseDown={(e) => e.preventDefault()} onClick={() => open(a.path)}>
              <img src={imageUrl(a.path.replace(/^images\//, ''))} alt="" draggable={false} />
            </button>
            {onRemove && (
              <button type="button" className="ca-imgthumb-x" aria-label="Remove image" title="Remove" onMouseDown={(e) => e.preventDefault()} onClick={() => onRemove(a)}>
                <Icon name="x" size={10} stroke={2.25} />
              </button>
            )}
          </span>
        ) : (
          <FileChip key={a.path} name={a.name} path={a.path} onRemove={onRemove ? () => onRemove(a) : undefined} />
        ),
      )}
    </div>
  );
}

/** The machine the images in what's shown are kept on, as teammates.ts `pictureFrom` names it: a
 *  session on another device refers to the images that device keeps. None for this one. */
export const ImagesFrom = createContext<string | null>(null);

/** A kept image in text: a click opens it, and a right-click offers it to copy as a picture
 *  (menus.ts `keptImageMenu`), saying beside it when that failed. One that isn't on this Mac (it
 *  was sent from another device, or cleared since), or that its device didn't send, says so in
 *  place of a broken picture; its device may have been away, so it can be asked again. */
export function KeptImage({ name, alt }: { name: string; alt: string }) {
  const from = useContext(ImagesFrom);
  // A teammate's computer sends one by where it's shown, as it does a picture in a reply.
  if (from && isTeammateKey(from)) return <AwayImage path={`images/${name}`} alt="" label={alt.trim() || 'Image'} />;
  return <KeptHere name={name} alt={alt} from={from} />;
}

function KeptHere({ name, alt, from }: { name: string; alt: string; from: string | null }) {
  const [missing, setMissing] = useState(false);
  const [again, setAgain] = useState(0);
  const [why, setWhy] = useState<string | null>(null);
  if (missing) {
    return (
      <span className="ca-desc-noimg">
        <Icon name="photo" size={13} />
        {from ? 'Image didn’t come from its machine' : 'Image not on this machine'}
        {from && (
          <button
            type="button"
            className="ca-linkbtn"
            onClick={(e) => {
              e.stopPropagation();
              setAgain((n) => n + 1);
              setMissing(false);
            }}
          >
            Try again
          </button>
        )}
      </span>
    );
  }
  const path = `images/${name}`;
  return (
    <>
      <button
        type="button"
        className="ca-desc-img"
        title="Open in Preview"
        onClick={(e) => {
          e.stopPropagation();
          open(path);
        }}
        onContextMenu={(e) => {
          // The picture's own menu, not the message's or the todo's it's in.
          e.preventDefault();
          e.stopPropagation();
          setWhy(null);
          void showContextMenu(keptImageMenu({ open: () => open(path), copy: () => void copyImage(path).catch((err: unknown) => setWhy(errorText(err))) }));
        }}
      >
        <img src={imageUrl(name, from, again)} alt={alt} draggable={false} onError={() => setMissing(true)} />
      </button>
      <FileWhy why={why} />
    </>
  );
}

/** Text as plain paragraphs with their links and files, and images: what Codealong sends a session
 *  by itself, in its conversation (ThreadRows.tsx). A todo's description is Markdown. */
export function DescriptionView({ text }: { text: string }) {
  return (
    <>
      {pieces(text).map((p, i): ReactNode => {
        if (p.kind === 'image') return <KeptImage key={`${i}:${p.name}`} name={p.name} alt={p.alt} />;
        const t = p.text.replace(/^\n+|\n+$/g, '');
        return t ? (
          <p key={i} className="ca-desc-text">
            <InlineText text={t} />
          </p>
        ) : null;
      })}
    </>
  );
}

interface DescriptionEditorProps {
  /** The saved text. */
  value: string;
  onSave: (text: string) => void;
  onError: (message: string) => void;
}

/** A list item's marker, which a description draws as such and its line leaves out. */
const LIST_MARK = /^[ \t]*(?:[-+*]|\d+[.)])[ \t]+/gm;

/** A description as one line, for a row or a card: its words as they read drawn as Markdown
 *  (`DescriptionEditor`): headings, emphasis and code without their marks, links as their
 *  words (threadFind.ts `plainOf`), and lists without their markers. A code block's lines stay
 *  as written, a diff's `+` and `-` and a shell comment's `#` with them, without its fences
 *  (`fencedParts`). Nothing is read again once it's plain: code that looks like an image stays. */
export function descriptionLine(description: string, max = 140): string {
  const read = fencedParts(description).map((p) => (p.code ? p.text : plainOf(p.text.replace(LIST_MARK, ''))));
  return oneLine(read.join('\n'), max);
}

/** Focus alone doesn't make the words a draft. Until you type, and once the board has what
 *  you typed, follow its changes even with the cursor here. Otherwise a save from the phone
 *  starts an autosave of the old words back over it. */
export function useTodoDraft(value: string, editing: boolean) {
  const [typed, setDraft] = useState<string | null>(null);
  useEffect(() => {
    if (!editing || typed === value) setDraft(null);
  }, [editing, typed, value]);
  return [typed ?? value, setDraft] as const;
}

export function DescriptionEditor({ value, onSave, onError }: DescriptionEditorProps) {
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useTodoDraft(value, editing);
  const areaRef = useRef<HTMLTextAreaElement>(null);
  const boxRef = useRef<HTMLDivElement>(null);
  const fileRef = useRef<HTMLInputElement>(null);
  // Where attachments go: the cursor when you last left it, else the end.
  const cursor = useRef<number | null>(null);
  const draftRef = useRef(draft);
  draftRef.current = draft;
  // The latest save, so a new board (and with it a new callback) doesn't restart the wait.
  const save = useRef(onSave);
  save.current = onSave;
  const latest = useRef({ editing, draft, value });
  latest.current = { editing, draft, value };
  // Selecting another todo swaps the panel before the text area sees a blur: save what's typed.
  useEffect(
    () => () => {
      const l = latest.current;
      if (l.editing && l.draft !== l.value) save.current(l.draft);
    },
    [],
  );

  // Saves a moment after you stop typing, and when you leave.
  useEffect(() => {
    if (!editing || draft === value) return;
    const id = window.setTimeout(() => save.current(draft), 700);
    return () => window.clearTimeout(id);
  }, [draft, editing, value]);

  useEffect(() => {
    const el = areaRef.current;
    if (!el) return;
    el.style.height = 'auto';
    el.style.height = `${el.scrollHeight + 2}px`;
  }, [draft, editing]);

  const startEditing = () => {
    setEditing(true);
    window.requestAnimationFrame(() => {
      const el = areaRef.current;
      if (!el) return;
      el.focus();
      const end = el.value.length;
      el.setSelectionRange(end, end);
    });
  };

  const finish = () => {
    if (draftRef.current !== value) onSave(draftRef.current);
    setEditing(false);
  };

  // Attachments go in at once and save at once, editing or not.
  const addAttachments = (kept: Attachment[]) => {
    const current = draftRef.current;
    const r = insertAttachments(current, cursor.current ?? current.length, kept);
    cursor.current = r.cursor;
    setDraft(r.text);
    onSave(r.text);
    if (editing) {
      window.requestAnimationFrame(() => areaRef.current?.setSelectionRange(r.cursor, r.cursor));
    }
  };
  const addFiles = (files: File[]) => {
    keepFiles(files)
      .then(addAttachments)
      .catch((e: unknown) => onError(errorText(e)));
  };
  useFileDrop(boxRef, addAttachments, onError);

  const attached = attachmentsIn(editing ? draft : value);
  return (
    <div ref={boxRef} className={cx('ca-desc', editing && 'is-editing')}>
      {editing ? (
        <>
          <textarea
            ref={areaRef}
            className="ca-desc-area"
            value={draft}
            rows={4}
            spellCheck
            placeholder="What should the agent know? Paste or drop screenshots and files here."
            onChange={(e) => {
              setDraft(e.target.value);
              cursor.current = e.target.selectionStart;
            }}
            onSelect={(e) => (cursor.current = e.currentTarget.selectionStart)}
            onPaste={(e) => {
              const files = filesToAttach(e);
              if (files.length === 0) return;
              e.preventDefault();
              cursor.current = e.currentTarget.selectionStart;
              addFiles(files);
            }}
            onBlur={finish}
            onKeyDown={(e) => {
              if (e.key === 'Escape' || (e.key === 'Enter' && cmd(e))) {
                e.preventDefault();
                e.stopPropagation();
                areaRef.current?.blur();
              }
            }}
          />
          <AttachmentStrip
            items={attached}
            onRemove={(a) => {
              const text = withoutAttachment(draftRef.current, a.path);
              setDraft(text);
              onSave(text);
            }}
          />
        </>
      ) : (
        <div
          className={cx('ca-desc-view', !value.trim() && 'is-empty')}
          role="button"
          tabIndex={0}
          title="Click to edit"
          onClick={(e) => {
            // What it draws has controls of its own (a link, a code block's Copy, a carousel's
            // arrows, a Markdown file's preview, whose dialog React bubbles here from its portal),
            // and its words can be selected to copy: using one of those, or letting go of a
            // selection, isn't a click to edit.
            const at = e.target as Element;
            const control = at.closest('a, button, input, textarea, select');
            const selected = window.getSelection();
            if (!e.currentTarget.contains(at) || (control && e.currentTarget.contains(control))) return;
            if (selected && !selected.isCollapsed && e.currentTarget.contains(selected.anchorNode)) return;
            startEditing();
          }}
          onKeyDown={(e) => {
            if (e.key !== 'Enter') return;
            e.stopPropagation();
            // Enter on a control in it (a code block's Copy, a link) is that control's.
            if (e.target !== e.currentTarget) return;
            e.preventDefault();
            startEditing();
          }}
        >
          {value.trim() ? <Markdown text={value} written /> : <span>Add a description. Paste or drop screenshots and files here.</span>}
        </div>
      )}
      <div className="ca-desc-foot">
        <button
          type="button"
          className="ca-linkbtn"
          onMouseDown={(e) => e.preventDefault()}
          onClick={() => {
            if (editing && areaRef.current) cursor.current = areaRef.current.selectionStart;
            fileRef.current?.click();
          }}
        >
          <Icon name="paperclip" size={13} />
          Attach
        </button>
        {editing && <small>{keysIn('Esc or ⌘⏎ when you’re done')}</small>}
        <input
          ref={fileRef}
          type="file"
          multiple
          hidden
          onChange={(e) => {
            const files = [...(e.target.files ?? [])];
            e.target.value = '';
            if (files.length > 0) addFiles(files);
          }}
        />
      </div>
    </div>
  );
}
