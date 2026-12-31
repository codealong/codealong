// The words of the quick panel's box: what's attached, over them as in a session's box, the text,
// which grows as you write, the shortcut's hint while it's empty, and the prompt Send to sends. QuickMic, which talks into it, is in
// the box's foot (QuickBar.tsx).

import type { Dispatch, KeyboardEvent, RefObject, SetStateAction } from 'react';
import { talkTo } from '../api';
import { filesToAttach, keepFiles } from '../attachInput';
import { IMPROVE_PLACEHOLDER } from '../improve';
import { nowPlaceholder, type ListenKept } from '../listening';
import { keysIn } from '../platform';
import { QUICK_PLACEHOLDER, SEND_TO_PLACEHOLDER, type QuickDraft } from '../quick';
import { errorText } from '../report';
import type { Attachment, Talk } from '../types';
import { AttachmentStrip } from './DescriptionEditor';
import { cx, Icon, Kbd } from './primitives';
import { Level } from './Said';
import type { Heard } from './useQuickDictation';

export interface QuickInputProps {
  input: RefObject<HTMLTextAreaElement | null>;
  inSendTo: boolean;
  sendTo: string | null;
  setSendTo: (v: string | null) => void;
  boxText: string;
  text: string;
  setText: (v: string) => void;
  setCaret: (v: number) => void;
  setRecall: (v: number | null) => void;
  setActiveKey: (v: string | null) => void;
  hearingHere: Heard | null;
  talking: boolean;
  listen: boolean;
  listenHow: ListenKept | null;
  improve: { shots: Attachment[] } | null;
  setImprove: Dispatch<SetStateAction<{ shots: Attachment[] } | null>>;
  draft: QuickDraft | null;
  historyCount: number;
  shortcut: string | null;
  attached: Attachment[];
  setAttached: Dispatch<SetStateAction<Attachment[]>>;
  shots: Attachment[];
  addAttachments: (kept: Attachment[]) => void;
  setError: (e: string | null) => void;
  onInputKey: (e: KeyboardEvent<HTMLTextAreaElement>) => void;
  closeSendTo: () => void;
  /** What the empty box says, where it isn't the quick panel's. */
  hint?: string;
}

export function QuickInput(props: QuickInputProps) {
  const {
    input,
    inSendTo,
    sendTo,
    setSendTo,
    boxText,
    text,
    setText,
    setCaret,
    setRecall,
    setActiveKey,
    hearingHere,
    talking,
    listen,
    listenHow,
    improve,
    setImprove,
    draft,
    historyCount,
    shortcut,
    attached,
    setAttached,
    shots,
    addAttachments,
    setError,
    onInputKey,
    closeSendTo,
    hint,
  } = props;

  return (
    <div className="ca-quick-head">
      {attached.length + shots.length > 0 && (
        <div className="ca-quick-attached">
          <AttachmentStrip
            items={[...shots, ...attached]}
            onRemove={(a) => (shots.some((s) => s.path === a.path) ? setImprove((i) => i && { shots: i.shots.filter((s) => s.path !== a.path) }) : setAttached((prev) => prev.filter((x) => x.path !== a.path)))}
          />
        </div>
      )}
      <div className="ca-quick-input">
        <textarea
          ref={input}
          value={inSendTo ? (sendTo ?? '') : boxText}
          // Not typed into while a press is heard into it, from its first word to its last:
          // where the words go is where the box was when it began, and what shows meanwhile
          // is drawn, not written.
          readOnly={!!hearingHere}
          rows={1}
          spellCheck={!inSendTo}
          aria-label={inSendTo ? SEND_TO_PLACEHOLDER : listen ? 'What the meeting is' : hint ? 'First prompt for the new session' : 'Search or prompt'}
          placeholder={inSendTo ? SEND_TO_PLACEHOLDER : hint && !talking ? hint : talking ? 'Listening…' : listen && listenHow ? nowPlaceholder(listenHow.role) : improve ? IMPROVE_PLACEHOLDER : draft ? `${QUICK_PLACEHOLDER} · ↑ brings back your draft` : historyCount ? `${QUICK_PLACEHOLDER} · ↑ for earlier prompts` : QUICK_PLACEHOLDER}
          onChange={(e) => {
            setActiveKey(null);
            if (inSendTo) {
              setSendTo(e.target.value);
              return;
            }
            setText(e.target.value);
            setCaret(e.target.selectionStart);
            setRecall(null);
          }}
          onSelect={(e) => !inSendTo && setCaret(e.currentTarget.selectionStart)}
          onKeyDown={onInputKey}
          onPaste={(e) => {
            const files = filesToAttach(e);
            if (files.length === 0) return;
            e.preventDefault();
            keepFiles(files)
              .then(addAttachments)
              .catch((err: unknown) => setError(errorText(err)));
          }}
        />
        {shortcut && !text && !inSendTo && !talking && (
          <span className="ca-quick-hotkey" title="Opens this panel from any app. Change it in Settings.">
            {shortcut}
          </span>
        )}
      </div>
      {inSendTo && (
        // The prompt Send to sends, as written; a click puts it back in the box, as Escape does.
        <button type="button" className="ca-quick-sending" title="Edit the prompt (Esc)" onMouseDown={(e) => e.preventDefault()} onClick={closeSendTo}>
          <Icon name="send" size={12} />
          <span className="ca-quick-sending-text">{text.trim()}</span>
          <Kbd keys={['esc']} />
        </button>
      )}
    </div>
  );
}

/** Talks into the box (dictation.rs), while voice is on: a click begins it and another ends it, as
 *  the key held to talk going down and coming up. */
export function QuickMic({ talking, talk, talkKeys, setError }: { talking: boolean; talk: Talk | null; talkKeys: string | null; setError: (e: string | null) => void }) {
  return (
    <button
      type="button"
      className={cx('ca-quick-tool', 'ca-quick-mic', talking && 'is-on')}
      aria-pressed={talking}
      aria-label={talking ? 'Stop listening' : 'Dictate'}
      title={keysIn(
        talking
          ? 'Listening: click, or let go of the key, and what you said is typed here. With Shift held as you do, it starts a session with it at once.'
          : `Dictate, and what you say is typed here: click, and click again when you’re done${talkKeys ? `, or hold ${talkKeys} from any app` : ''}. With Shift held as you stop, it starts a session with it at once.`,
      )}
      // The keyboard stays in the box, where the words go.
      onMouseDown={(e) => e.preventDefault()}
      onClick={() => void talkTo(!talking).catch((e: unknown) => setError(errorText(e)))}
    >
      {talking && talk ? <Level level={talk.level} /> : <Icon name="microphone" size={15} />}
    </button>
  );
}
