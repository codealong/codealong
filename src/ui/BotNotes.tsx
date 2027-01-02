// A bot's notes, on a tab of their own in its settings (BotDialog.tsx): all of its `notes.md`, which
// each of its sessions reads first and adds to, drawn as a meeting's are (Meetings.tsx) and read
// again as the bot writes them. A file they name opens in the file preview, one written without its
// start found from the bot's own folder, then from where it works. The file itself is a click away,
// in the Finder or your editor. A bot on another machine has its notes sent from there (bots/home.rs
// `Action::Notes`), to read: the file, and what it names, are that machine's.

import { useEffect, useState } from 'react';
import { botNotes, editFile, fileText, revealFile } from '../api';
import { botAddress } from '../botConversation';
import { shortOf } from '../devices';
import { absolute, agoPhrase } from '../format';
import { errorText } from '../report';
import type { BotItem, BotNotes as Notes } from '../types';
import { ImagesFrom } from './DescriptionEditor';
import { SessionFilesHost } from './filePreview/SessionFiles';
import { Markdown } from './Markdown';
import { Button } from './primitives';

const NONE: Notes = { text: '', clipped: false, at: null };

/** The notes of a bot here, last written `at`. */
async function notesHere(path: string, at: number | null): Promise<Notes> {
  if (at == null) return NONE;
  const r = await fileText(path, false);
  if (r.kind === 'text') return { text: r.text, clipped: r.clipped, at };
  throw new Error(r.kind === 'binary' ? 'They aren’t text.' : 'macOS asks before Codealong reads that folder.');
}

interface BotNotesProps {
  /** As the board has it now, rather than as its settings opened on it: it may be writing them. */
  bot: BotItem;
  /** The machine it lives on, when it's another. */
  machine?: string;
  now: number;
}

export function BotNotes({ bot, machine, now }: BotNotesProps) {
  const [read, setRead] = useState<Notes | null>(null);
  /** Why they couldn't be read, and why the file didn't open. */
  const [unread, setUnread] = useState<string | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const [asked, ask] = useState(0);
  const away = !!machine;
  const { id, notes: path, notesAt = null } = bot;
  // One elsewhere doesn't say when it writes them: they're read again as it says something.
  const moved = away ? bot.said : notesAt;
  useEffect(() => {
    let live = true;
    (away ? botNotes(id) : notesHere(path, notesAt)).then(
      (notes) => {
        if (!live) return;
        setRead(notes);
        setUnread(null);
      },
      (e: unknown) => live && setUnread(errorText(e)),
    );
    return () => {
      live = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- `moved` stands for `notesAt`, which a bot elsewhere hasn't got
  }, [id, path, away, moved, asked]);
  const tried = (work: Promise<unknown>) => {
    setFailed(null);
    work.catch((e: unknown) => setFailed(errorText(e)));
  };

  // The ways to a file here stay when it can't be read, which is when you'd want them.
  const at = away ? (read?.at ?? null) : notesAt;
  const text = read?.text.trim() ? read.text : null;
  return (
    <section className="ca-botnotes" aria-label="Its notes">
      {at != null && (
        <header className="ca-botnotes-head">
          <span title={away ? absolute(at) : `${path}\n${absolute(at)}`}>
            Written {agoPhrase(at, now)}
            {away && ` on ${machine}`}
          </span>
          {!away && (
            <>
              <Button variant="ghost" size="sm" icon="folder" title="Show its notes in the Finder, in its folder with whatever else it keeps" onClick={() => tried(revealFile(path))}>
                Show in Finder
              </Button>
              <Button variant="ghost" size="sm" icon="pencil" title="Open its notes in your editor" onClick={() => tried(editFile(path, null))}>
                Open
              </Button>
            </>
          )}
        </header>
      )}
      {failed && <span role="alert" className="ca-form-error">{failed}</span>}
      {unread && (
        <div className="ca-scheddlg-row">
          <span role="alert" className="ca-form-error">{unread}</span>
          <Button size="sm" variant="ghost" onClick={() => ask((n) => n + 1)}>Try again</Button>
        </div>
      )}
      {!read && !unread && away && <div role="status">Reading its notes from {machine}…</div>}
      {read && !text && <p className="ca-schedinsp-note">No notes yet: its sessions write them as they go.</p>}
      {text && (
        <div className="ca-botnotes-doc">
          {away ? (
            <ImagesFrom.Provider value={shortOf(id)}>
              <Markdown text={text} />
            </ImagesFrom.Provider>
          ) : (
            <SessionFilesHost sessionKey={botAddress(id)} device={null} folder={path.replace(/[\\/][^\\/]*$/, '')} worktree={bot.folder} moved={bot.said ?? 0}>
              <Markdown text={text} />
            </SessionFilesHost>
          )}
        </div>
      )}
      {read?.clipped && <p className="ca-schedinsp-note">They go on: this is the start of them. {away ? `The rest is on ${machine}.` : 'Open them to see the rest.'}</p>}
    </section>
  );
}
