// Fork from here asks for the prompt first when there is no history to copy or a
// comment has hidden context. Rewind to this question does the same from your answers to
// questions the agent asked: the copy goes on from just after it asked them, with the answers you
// give again. SessionPanel.tsx holds the dialogs, so every window showing a session asks the same.
// The session itself carries on as it was, and the files stay as they are: only the conversation
// goes back.

import { useLayoutEffect, useRef, useState } from 'react';
import { shortOf } from '../devices';
import { useLatest } from '../latest';
import { REPLY_CHORDS, type SessionActions } from '../menus';
import { chordPressed, cmd, keysIn } from '../platform';
import { splitAttachments, withAttachments } from '../todos';
import type { Answers, Question, Session, TranscriptItem } from '../types';
import { AttachmentStrip, ImagesFrom } from './DescriptionEditor';
import { Button, Dialog } from './primitives';
import { answeredBefore, QuestionSteps, useQuestionPicks } from './QuestionList';

export function useMessageFork(s: Session, actions?: SessionActions) {
  const { key } = s;
  // Most prompts go straight into the new copy's draft. There's no session to
  // show before the first one. Artifact comments need their hidden context on send.
  const forkAt = actions?.forkAt;
  const edit = actions?.edit;
  const [editing, setEditing] = useState<{ key: string; prompt: TranscriptItem; first: boolean } | null>(null);
  const fork = (it: TranscriptItem, first: boolean) => {
    if (it.kind === 'agent') forkAt?.({ kind: 'through', cursor: it.cursor });
    else if (first || it.link) setEditing({ key, prompt: it, first });
    else forkAt?.({ kind: 'before', cursor: it.cursor }, it.text);
  };
  // Rewind to this question asks the questions again first, in the same way.
  const [rewinding, setRewinding] = useState<{ key: string; answered: TranscriptItem; questions: Question[] } | null>(null);
  return {
    onFork: forkAt && fork,
    onRewind: edit && ((answered: TranscriptItem, questions: Question[]) => setRewinding({ key, answered, questions })),
    dialogs: (
      <>
        {forkAt && edit && editing?.key === key && <EditDialog session={s} prompt={editing.prompt} first={editing.first} onEdit={editing.first ? (cursor, text) => forkAt({ kind: 'first', cursor }, text) : edit} onClose={() => setEditing(null)} />}
        {edit && rewinding?.key === key && <RewindDialog session={s} answered={rewinding.answered} questions={rewinding.questions} onRewind={edit} onClose={() => setRewinding(null)} />}
      </>
    ),
  };
}

/** What the copy is, for the dialog's lede. */
export function editWords(s: Pick<Session, 'title'>): string {
  return `A copy of “${s.title}” goes on from just before this message, with your edit in its place. This session stays as it is, and so do the files: only the conversation goes back.`;
}

interface EditDialogProps {
  first?: boolean;
  session: Session;
  /** The prompt of yours it goes back to. */
  prompt: TranscriptItem;
  /** Forks the session from before the prompt at `cursor`, `text` in its place (menus.ts `edit`). */
  onEdit: (cursor: number, text: string) => void;
  onClose: () => void;
}

/** Asks for your edit of a prompt before a copy goes on from just before it. The images and files
 *  it came with show in a strip under its words, as the reply box shows them, and go with the
 *  edit unless taken out: the prompt's text refers to them as kept attachments (transcript.rs
 *  `shown_in`), which the copy's first prompt carries as any sent from here does. */
export function EditDialog({ session: s, prompt, first, onEdit, onClose }: EditDialogProps) {
  const [{ text: words, attachments }] = useState(() => splitAttachments(prompt.text));
  const [text, setText] = useState(words);
  const [attached, setAttached] = useState(attachments);
  const full = withAttachments(text, attached);
  const box = useRef<HTMLTextAreaElement>(null);
  // At the end of what you wrote, to go on from there: WebKit puts the caret at the start of a box
  // focused for the first time (primitives.tsx `BoxText`). Synchronous at commit (`useLayoutEffect`)
  // so focus is already in the box before passive effects (`useFocusTrap`) or paint.
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    el.focus();
    el.setSelectionRange(el.value.length, el.value.length);
  }, []);
  const fork = () => {
    if (!full.trim()) return;
    onEdit(prompt.cursor, full);
    onClose();
  };
  return (
    <Dialog
      className="ca-editdlg"
      title="Fork from here"
      lede={first ? `This is the first message. Sending starts a new conversation in the same folder and leaves “${s.title}” unchanged.` : editWords(s)}
      onClose={onClose}
      onSubmit={fork}
      foot={
        <>
          <Button variant="ghost" size="sm" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="primary" size="sm" type="submit" icon="git-fork" disabled={!full.trim()} title={keysIn('⌘⏎')}>
            Fork and send
          </Button>
        </>
      }
    >
      <label className="ca-field ca-editdlg-text">
        <span>Your message</span>
        <textarea
          ref={box}
          value={text}
          rows={Math.min(14, Math.max(4, text.split('\n').length + 1))}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && cmd(e)) {
              e.preventDefault();
              fork();
            }
          }}
        />
      </label>
      {attached.length > 0 && (
        <div className="ca-editdlg-attached">
          <AttachmentStrip items={attached} onRemove={(a) => setAttached(attached.filter((x) => x.path !== a.path))} />
        </div>
      )}
    </Dialog>
  );
}

/** What the copy goes on with once you've answered its questions again, as your message: your
 *  answers, a line each, as Claude Code hands an agent answers (`"question"="answer"`, several
 *  joined). Its last call, the one that asked, ends in the copy with no answer ("interrupted"),
 *  so the message says what they answer. A question left unanswered isn't there. */
export function answersPrompt(questions: Question[], answers: Answers): string {
  const lines = questions.flatMap((q) => {
    const a = answers[q.question];
    if (a === undefined) return [];
    return [`"${q.question}"="${Array.isArray(a) ? a.join(', ') : a}"`];
  });
  return `My answers to the ${questions.length > 1 ? 'questions' : 'question'} you just asked:\n${lines.join('\n')}`;
}

/** What the copy is, for the rewind dialog's lede. */
export function rewindWords(s: Pick<Session, 'title'>, several: boolean): string {
  return `A copy of “${s.title}” goes back to ${several ? 'these questions' : 'this question'} and goes on from the answers you give here. This session stays as it is, and so do the files: only the conversation goes back.`;
}

/** Its title, and the menu item's words without the ellipsis. */
export function rewindTitle(several: boolean): string {
  return several ? 'Rewind to these questions' : 'Rewind to this question';
}

interface RewindDialogProps {
  session: Session;
  /** Your answers: the result of the call that asked them. */
  answered: TranscriptItem;
  /** The questions it asked. */
  questions: Question[];
  /** Forks the session from before your answers at `cursor`, `text` going to the copy (menus.ts
   *  `edit`). */
  onRewind: (cursor: number, text: string) => void;
  onClose: () => void;
}

/** Asks the questions again, your answers to them picked, before a copy goes on from just after
 *  they were asked with the answers you give, which it goes on with rather than asking them
 *  again (claude/mod.rs `fork_from`). */
export function RewindDialog({ session: s, answered, questions, onRewind, onClose }: RewindDialogProps) {
  const p = useQuestionPicks(questions, () => answeredBefore(questions, answered.answers ?? {}));
  const several = questions.length > 1;
  const fork = () => {
    if (!p.ready) return;
    onRewind(answered.cursor, answersPrompt(questions, p.answers));
    onClose();
  };
  // ⌘⏎ goes on to a question with no answer yet, as in the box that answers them; with none, it
  // forks. Fork and answer forks with questions left unanswered too, as they may have been.
  const answer = () => (p.next !== null ? p.go(p.next) : fork());
  const latest = useLatest(answer);
  // Wherever the keyboard is in the dialog, which takes it itself as it opens. The box for your
  // own answer takes ⌘⏎ first, and leaves it to the input method while it composes. From the commit
  // that shows it, as Escape is (`useEscape`).
  useLayoutEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.isComposing || !chordPressed(REPLY_CHORDS.send, e)) return;
      e.preventDefault();
      latest.current();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [latest]);
  return (
    <Dialog
      className="ca-rewinddlg"
      title={rewindTitle(several)}
      lede={rewindWords(s, several)}
      onClose={onClose}
      foot={
        <>
          <Button variant="ghost" size="sm" onClick={onClose}>
            Cancel
          </Button>
          {p.next !== null && (
            <Button size="sm" title={keysIn('⌘⏎')} onClick={() => p.next !== null && p.go(p.next)}>
              Next
            </Button>
          )}
          <Button variant="primary" size="sm" icon="git-fork" disabled={!p.ready} title={p.next === null ? keysIn('⌘⏎') : undefined} onClick={fork}>
            Fork and answer
          </Button>
        </>
      }
    >
      {/* The dialog's body scrolls, under its head and over its foot, where a card is short. */}
      <div className="ca-dialog-body ca-rewinddlg-questions">
        {/* The files its words name are on the session's device, which may be another of yours. */}
        <ImagesFrom.Provider value={shortOf(s.key)}>
          <QuestionSteps questions={questions} picks={p} busy={false} onAnswer={answer} />
        </ImagesFrom.Provider>
      </div>
    </Dialog>
  );
}
