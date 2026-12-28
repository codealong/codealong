// The reply box's send button: a round Stop button while a turn runs with an empty box, a single
// action button for `!` commands, slash commands, and side conversations, or a compact split Send
// pill (`[ ↑ | ▾ ]`) whose caret opens secondary send modes (Send and mark done `⌥⌘⏎`, Send and
// next `⌘⏎`, Send now `⌃⏎`) upward over the conversation without adding vertical height.

import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from 'react';
import { openCall } from '../api';
import { useVoice } from '../listening';
import { chordKeys, REPLY_CHORDS } from '../menus';
import { keysIn } from '../platform';
import { advanceClickHint, type QueueAdvance } from '../queue';
import { shortcutLabel } from '../quick';
import { errorText } from '../report';
import { dropBegunIn, talkedInto, talkInto, talksHere, useGoing } from '../talk';
import { cx, Icon, Kbd } from './primitives';
import { Level } from './Said';
import { useDismiss, useEscape } from './useDismiss';

export interface SendButtonProps {
  /** Turn is running and box is empty: render Stop instead of Send. */
  stopButton: boolean;
  stopping: boolean;
  onStop: () => void;
  /** Standard single-button overrides (`!`, `/command`, or side conversation). */
  single?: {
    icon: string;
    label: string;
    title: string;
    disabled: boolean;
    onClick: (altKey: boolean) => void;
  } | null;
  /** Standard Send state when rendering the split Send pill. */
  disabled: boolean;
  title: string;
  canSendDone: boolean;
  canSendNow: boolean;
  hasNext: boolean;
  onSend: (e?: Pick<MouseEvent, 'metaKey' | 'ctrlKey'>) => void;
  onSendNext?: () => void;
  onSendDone?: () => void;
  onSendNow?: () => void;
  onMenuClose?: () => void;
  /** Called synchronously after commit whenever the split Send menu opens or closes. */
  onMenuOpenChange?: (open: boolean) => void;
}

export function SendButton({ stopButton, stopping, onStop, single, disabled, title, canSendDone, canSendNow, hasNext, onSend, onSendNext, onSendDone, onSendNow, onMenuClose, onMenuOpenChange }: SendButtonProps) {
  const [open, setOpen] = useState(false);
  const wrapRef = useRef<HTMLDivElement>(null);
  const toggledOnDown = useRef(false);
  const onMenuOpenChangeRef = useRef(onMenuOpenChange);
  onMenuOpenChangeRef.current = onMenuOpenChange;
  const showSplit = canSendDone || canSendNow || hasNext;
  const canShowMenu = !stopButton && !single && showSplit && !disabled;
  const menuOpen = open && canShowMenu;
  // Reset `open` whenever the split pill becomes unavailable or disabled so a later click on the
  // caret never toggles stale `true -> false` instead of opening.
  useEffect(() => {
    if (!canShowMenu && open) setOpen(false);
  }, [canShowMenu, open]);
  useLayoutEffect(() => {
    onMenuOpenChangeRef.current?.(menuOpen);
    return () => onMenuOpenChangeRef.current?.(false);
  }, [menuOpen]);
  // Outside clicks dismiss without stealing focus back to the box; Escape returns focus.
  useDismiss(wrapRef, () => setOpen(false), { when: menuOpen, keys: 'none' });
  useEscape(() => {
    setOpen(false);
    onMenuClose?.();
  }, menuOpen);

  if (stopButton) {
    return (
      <button type="button" className="ca-composer-send is-stop" aria-label={stopping ? 'Stopping' : 'Stop'} title={keysIn('Stop its turn (⌘., or esc twice)')} disabled={stopping} onClick={onStop}>
        <Icon name="player-stop" size={12} stroke={2} />
      </button>
    );
  }

  if (single) {
    return (
      <button type="button" className="ca-composer-send" aria-label={single.label} title={single.title} disabled={single.disabled} onClick={(e) => single.onClick(e.altKey)}>
        <Icon name={single.icon} size={16} stroke={2} />
      </button>
    );
  }

  if (!showSplit) {
    return (
      <button type="button" className="ca-composer-send" aria-label="Send" title={title} disabled={disabled} onClick={(e) => onSend(e)}>
        <Icon name="arrow-up" size={16} stroke={2} />
      </button>
    );
  }

  const keepFocus = (e: { preventDefault: () => void }) => e.preventDefault();
  const pick = (run?: () => void) => () => {
    setOpen(false);
    run?.();
  };

  return (
    <div ref={wrapRef} className={cx('ca-composer-send-split', disabled && 'is-disabled', menuOpen && 'is-open')}>
      <button
        type="button"
        className="ca-composer-send is-split-main"
        aria-label="Send"
        title={title}
        disabled={disabled}
        onMouseDown={keepFocus}
        onClick={(e) => {
          setOpen(false);
          onSend(e);
        }}
      >
        <Icon name="arrow-up" size={16} stroke={2} />
      </button>
      <button
        type="button"
        className="ca-composer-send is-split-caret"
        aria-label="More send options"
        aria-haspopup="menu"
        aria-expanded={menuOpen}
        title={keysIn(canSendDone ? 'More send options: Send and mark done (⌥⌘⏎)' : 'More send options')}
        disabled={disabled}
        onMouseDown={(e) => {
          if (disabled || e.button !== 0) return;
          // Open immediately on press and keep textarea focus so blur/layout shifts or slight
          // trackpad drift off the caret never swallow the first click.
          e.preventDefault();
          toggledOnDown.current = true;
          setOpen((was) => !was);
        }}
        onClick={(e) => {
          const handled = toggledOnDown.current && e.detail > 0;
          toggledOnDown.current = false;
          if (!handled && !disabled) setOpen((was) => !was);
        }}
      >
        <Icon name="chevron-down" size={10} stroke={2.25} />
      </button>
      {menuOpen && (
        <div className="ca-menu ca-send-menu" role="menu" aria-label="Send options">
          <button type="button" className="ca-menu-item" role="menuitem" onMouseDown={keepFocus} onClick={pick(() => onSend())}>
            <Icon name="arrow-up" size={14} />
            <span className="ca-menu-label">Send</span>
            <Kbd keys={['⏎']} />
          </button>
          {hasNext && onSendNext && (
            <button type="button" className="ca-menu-item" role="menuitem" onMouseDown={keepFocus} onClick={pick(onSendNext)}>
              <Icon name="arrow-up" size={14} />
              <span className="ca-menu-label">Send and next</span>
              <Kbd keys={chordKeys(REPLY_CHORDS.send)} />
            </button>
          )}
          {canSendDone && onSendDone && (
            <button type="button" className="ca-menu-item" role="menuitem" onMouseDown={keepFocus} onClick={pick(onSendDone)}>
              <Icon name="circle-check" size={14} />
              <span className="ca-menu-label">
                <span>{hasNext ? 'Send, mark done and next' : 'Send and mark done'}</span>
                <span className="ca-menu-detail">Marks done once finished without follow-up</span>
              </span>
              <Kbd keys={chordKeys(REPLY_CHORDS.sendDone)} />
            </button>
          )}
          {canSendNow && onSendNow && (
            <button type="button" className="ca-menu-item" role="menuitem" onMouseDown={keepFocus} onClick={pick(onSendNow)}>
              <Icon name="bolt" size={14} />
              <span className="ca-menu-label">
                <span>Send now</span>
                <span className="ca-menu-detail">Into the turn it’s taking</span>
              </span>
              <Kbd keys={chordKeys(REPLY_CHORDS.sendNow)} />
            </button>
          )}
        </div>
      )}
    </div>
  );
}

/** What Send says on hover: ⏎ sends, ⌥⌘⏎ sends and marks done once finished cleanly, and where
 *  the turn it's taking can take a message at once, ⌃⏎ sends it into that turn now. */
export function sendTitle(sendsNow: boolean, sendsDone = false, sendsNext = false): string {
  const parts = ['Send (⏎)'];
  if (sendsNext) parts.push('Send and next (⌘⏎ or ⌘-click)');
  if (sendsDone) parts.push('Send and mark done (⌥⌘⏎)');
  if (sendsNow) parts.push('Send now, into the turn it’s taking (⌃⏎)');
  return parts.join(' · ');
}

/** Hover text for the main Send button, combining waiting-decline copy or normal send modes with
 *  the ⌘-click queue-advance hint when in a queue. */
export function sendButtonTitle(o: { waiting?: boolean; denies?: 'call' | 'question'; canSendNow: boolean; canSendDone: boolean; advance?: Pick<QueueAdvance, 'hasNext' | 'promptsAdvance'> }): string {
  if (o.waiting) {
    const base = keysIn(o.denies === 'question' ? 'Decline it, and send this instead (⏎)' : o.denies ? 'Deny it, and send this instead (⏎)' : 'Send this once it isn’t waiting on you');
    return o.denies ? (advanceClickHint(base, o.advance) ?? base) : base;
  }
  const base = keysIn(sendTitle(o.canSendNow, o.canSendDone, !!o.advance?.hasNext));
  return o.advance?.hasNext ? base : (advanceClickHint(base, o.advance) ?? base);
}

/** Placeholder for a side conversation's box: says it queues while answering, with stop keys when
 *  keys show all the time. */
export function asideHint(running: boolean, keysAlways: boolean): string {
  if (!running) return 'Ask on the side';
  return 'Ask on the side: it takes this after its current turn' + (keysAlways ? keysIn(' · esc twice or ⌘. stops its turn') : '');
}

/** Hover text for a side conversation's submit button: offers ⌃⏎ Send now while answering. */
export function asideTitle(sendsNow: boolean): string {
  return sendsNow ? 'Ask on the side (⏎) · Send now, into the turn it’s taking (⌃⏎)' : 'Ask the side conversation (⏎)';
}

/** The box's microphone, while voice is on, in a window that types what's said (not the bar's):
 *  a click begins talking into the box, its caret where the words go, and another ends it. */
export function TalkButton({ box, onFailed }: { box: RefObject<HTMLTextAreaElement | null>; onFailed: (text: string) => void }) {
  const voice = useVoice();
  const going = useGoing();
  useEffect(() => {
    const field = box.current;
    return () => {
      if (field) dropBegunIn(field);
    };
  }, [box]);
  if (!voice.on || !talksHere()) return null;
  const mine = going && box.current && going.field === box.current ? going.talk : null;
  const keys = shortcutLabel(voice.talkKeys);
  const fail = (err: unknown) => onFailed(errorText(err));
  return (
    <button
      type="button"
      className={cx('ca-composer-send', 'ca-composer-mic', mine && 'is-on')}
      aria-pressed={!!mine}
      aria-label={mine ? 'Stop listening' : 'Dictate'}
      title={keysIn(
        mine
          ? 'Listening: click again, or ⏎, and what you said is typed here, to read over before it’s sent.'
          : `Dictate, and what you say is typed here: click, and click again when you’re done${keys ? `, or hold ${keys}` : ''}.`,
      )}
      onMouseDown={(e) => e.preventDefault()}
      onClick={() => {
        const field = box.current;
        if (!field) return;
        void (mine ? talkedInto(field) : talkInto(field)).catch(fail);
      }}
    >
      {mine ? <Level level={mine.level} /> : <Icon name="microphone" size={14} stroke={2} />}
    </button>
  );
}

/** Calls a session or a bot from its box, beside the microphone, while voice is on: hands free,
 *  where the microphone's click types what you say. */
function CallButton({ who, onFailed }: { who: string | null; onFailed: (text: string) => void }) {
  const voice = useVoice();
  if (!voice.on || !who) return null;
  return (
    <button
      type="button"
      className="ca-composer-send ca-composer-mic"
      aria-label="Talk"
      title="Talk with it out loud, hands free. What you say goes to it as you say it, and its replies are read out."
      onMouseDown={(e) => e.preventDefault()}
      onClick={() => void openCall(who).catch((err: unknown) => onFailed(errorText(err)))}
    >
      <Icon name="waveform" size={14} stroke={2} />
    </button>
  );
}

/** A box's two ways to be spoken to: its microphone, which types what you say, and a call to `who`
 *  the box writes to, where that can be called. */
export function VoiceButtons({ box, who, onFailed }: { box: RefObject<HTMLTextAreaElement | null>; who: string | null; onFailed: (text: string) => void }) {
  return (
    <>
      <TalkButton box={box} onFailed={onFailed} />
      <CallButton who={who} onFailed={onFailed} />
    </>
  );
}
