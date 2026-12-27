// Top header of the quick panel: project picker, auto-growing search/prompt textarea,
// shortcut hotkey hint, voice dictation button, Send-to prompt banner, and attachment strip.

import type { Dispatch, KeyboardEvent, RefObject, SetStateAction } from 'react';
import { talkTo } from '../api';
import { filesToAttach, keepFiles } from '../attachInput';
import { IMPROVE_PLACEHOLDER } from '../improve';
import { nowPlaceholder, type ListenKept } from '../listening';
import { keysIn } from '../platform';
import { QUICK_PLACEHOLDER, SEND_TO_PLACEHOLDER, projectLabel, type QuickDraft } from '../quick';
import type { PickerKind } from '../quickKeys';
import { errorText } from '../report';
import type { Attachment, LogoStatus, ProjectIcon as IconSource, Talk } from '../types';
import { AttachmentStrip } from './DescriptionEditor';
import { Picker, type PickerSection } from './Picker';
import { cx, Icon, Kbd, Mark } from './primitives';
import { ProjectIcon } from './ProjectSaid';
import { Level } from './Said';
import type { Heard } from './useQuickDictation';

export interface QuickInputProps {
  input: RefObject<HTMLTextAreaElement | null>;
  picker: PickerKind | null;
  setPicker: Dispatch<SetStateAction<PickerKind | null>>;
  togglePicker: (k: PickerKind) => void;
  refocus: () => void;
  current: string;
  projectIcons: ReadonlyMap<string, IconSource>;
  logoStatus: LogoStatus;
  projectSections: PickerSection[];
  pickProject: (name: string, keep?: boolean) => void;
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
  talk: Talk | null;
  talkKeys: string | null;
  voiceOn: boolean;
  listen: boolean;
  listenHow: ListenKept;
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
}

export function QuickInput(props: QuickInputProps) {
  const {
    input,
    picker,
    setPicker,
    togglePicker,
    refocus,
    current,
    projectIcons,
    logoStatus,
    projectSections,
    pickProject,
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
    talk,
    talkKeys,
    voiceOn,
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
  } = props;

  return (
    <div className="ca-quick-head">
      <div className="ca-quick-input">
        <div className="ca-quick-pick">
          <button type="button" data-picker-trigger className="ca-quick-project" title={keysIn('Project (⌘P)')} aria-haspopup="dialog" aria-expanded={picker === 'project'} onClick={() => togglePicker('project')}>
            <ProjectIcon src={projectIcons.get(current)} size={16} fallback={<Mark size={16} status={logoStatus} />} />
            <span>{projectLabel(current)}</span>
            <Icon name="chevron-down" size={12} />
          </button>
          {picker === 'project' && (
            <Picker
              sections={projectSections}
              value={current}
              placeholder="Project"
              onPick={pickProject}
              onClose={() => {
                setPicker(null);
                refocus();
              }}
            />
          )}
        </div>
        <textarea
          ref={input}
          value={inSendTo ? (sendTo ?? '') : boxText}
          // Not typed into while a press is heard into it, from its first word to its last:
          // where the words go is where the box was when it began, and what shows meanwhile
          // is drawn, not written.
          readOnly={!!hearingHere}
          rows={1}
          spellCheck={!inSendTo}
          aria-label={inSendTo ? SEND_TO_PLACEHOLDER : listen ? 'What the meeting is' : 'Search or prompt'}
          placeholder={inSendTo ? SEND_TO_PLACEHOLDER : talking ? 'Listening…' : listen ? nowPlaceholder(listenHow.role) : improve ? IMPROVE_PLACEHOLDER : draft ? `${QUICK_PLACEHOLDER} ↑ brings back your draft` : historyCount ? `${QUICK_PLACEHOLDER} ↑ for earlier prompts` : QUICK_PLACEHOLDER}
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
        {/* Talking into the box (dictation.rs), while voice is on: a click begins it and another
            ends it, as the key held to talk going down and coming up. */}
        {voiceOn && !inSendTo && (
          <button
            type="button"
            className={cx('ca-quick-mic', talking && 'is-on')}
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
      {attached.length + shots.length > 0 && (
        <div className="ca-quick-attached">
          <AttachmentStrip
            items={[...shots, ...attached]}
            onRemove={(a) => (shots.some((s) => s.path === a.path) ? setImprove((i) => i && { shots: i.shots.filter((s) => s.path !== a.path) }) : setAttached((prev) => prev.filter((x) => x.path !== a.path)))}
          />
        </div>
      )}
    </div>
  );
}
