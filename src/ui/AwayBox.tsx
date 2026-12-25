// The foot of a message box while nothing reaches the device its message goes to (away.ts): a
// session's (SessionReply.tsx) and a bot's with no session (BotFace.tsx). The box itself is the one
// that was there, with what you'd written and the cursor in it, and takes more, by voice too: it
// keeps it as a draft, which you send once the device is back. So Send is off, saying when it will
// work, and what can only be changed there is said rather than picked.

import type { ReactNode, RefObject } from 'react';
import { awayKept, awaySends, type Away } from '../away';
import type { DeviceView, Session, StartAccount } from '../types';
import { ContextMeter } from './ContextMeter';
import { DeviceBadge } from './DeviceBadge';
import { AcceptAllBadge, ModeLabel } from './ModeLabel';
import { cx, Icon, OneLine } from './primitives';
import { TalkButton } from './SendButton';
import type { boxPlace } from './replyWays';
import { BoxPlace, SessionAgent } from './SessionAgent';

interface AwayFootProps {
  away: Away;
  /** Something's written, which the foot says is kept. */
  drafted: boolean;
  /** Why the last message didn't go, which is back in the box. */
  problem?: string | null;
  /** At its left, while the box is empty: how and where it runs. */
  who: ReactNode;
  /** Beside the microphone: which device and account it's on. */
  on: ReactNode;
  box: RefObject<HTMLTextAreaElement | null>;
  onFailed: (why: string) => void;
}

export function AwayFoot({ away, drafted, problem, who, on, box, onFailed }: AwayFootProps) {
  const says = problem || (drafted ? awayKept(away) : null);
  return (
    <div className="ca-composer-footrow">
      {says ? <OneLine className={cx('ca-composer-note is-kept', problem && 'is-error')} role="status" text={says} /> : <div className="ca-composer-tools ca-composer-who">{who}</div>}
      <div className="ca-composer-buttons">
        {on}
        <TalkButton box={box} onFailed={onFailed} />
        <button type="button" className="ca-composer-send" aria-label="Send" title={awaySends(away)} disabled>
          <Icon name="arrow-up" size={16} stroke={2} />
        </button>
      </div>
    </div>
  );
}

interface SessionAwayFootProps extends Pick<AwayFootProps, 'away' | 'drafted' | 'problem' | 'box' | 'onFailed'> {
  session: Session;
  account: StartAccount | undefined;
  machine: Pick<DeviceView, 'name' | 'short' | 'color' | 'online' | 'lastSeen'>;
  /** Where it runs, as its box says it (replyWays.ts `boxPlace`); none for a side conversation's
   *  box, whose copy has a mode and a place of its own. */
  place: ReturnType<typeof boxPlace> | null;
}

/** A session's: its mode and place at the left, and its context, device, account and model. */
export function SessionAwayFoot({ session: s, account, machine, place, ...foot }: SessionAwayFootProps) {
  const done = () => foot.box.current?.focus();
  return (
    <AwayFoot
      {...foot}
      who={
        place && (
          <>
            {s.live && s.mode && <ModeLabel mode={s.mode} small />}
            {s.acceptAll && <AcceptAllBadge />}
            <BoxPlace {...place} pick={null} onDone={done} />
          </>
        )
      }
      on={
        <>
          {place && <ContextMeter session={s} />}
          <DeviceBadge device={machine} now={Date.now()} />
          <SessionAgent session={s} account={account} onDone={done} />
        </>
      }
    />
  );
}
