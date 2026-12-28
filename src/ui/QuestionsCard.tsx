// The card of questions docked over a message box: a session's own (SessionApproval.tsx) and a
// bot's open asks (BotAsk.tsx). As it comes it's as tall as its questions, short of what the rest
// of the panel keeps, and a long question scrolls in what's left (QuestionList.css). Its top edge
// drags: up, over the conversation, then what waits to be sent and the header's lines under its
// title, until the question shows whole; down, to give the conversation room. It stays as you
// left it while that card is up (questionsBox.ts), and minimized it's one line, with no edge to
// drag.

import { useRef, type CSSProperties, type HTMLAttributes } from 'react';
import { setCardHeight, useCardHeight } from '../questionsBox';
import { cx } from './primitives';
import { TopGrip, type Tallness } from './TopGrip';

interface QuestionsCardProps extends HTMLAttributes<HTMLDivElement> {
  /** Whose card it is, a session's key or a bot's id, and which of its cards. */
  owner: string;
  card: string;
  folded?: boolean;
  /** False where there's nothing over it to grow into (a bot's bubble on the desktop). */
  grows?: boolean;
}

/** How tall the card is, and the shortest a drag leaves it: every part of it whole but the
 *  question, which keeps the least its own style gives it, so the buttons are never dragged out
 *  of sight. */
function tallness(card: HTMLElement): Tallness {
  const height = card.offsetHeight;
  const question = card.querySelector<HTMLElement>('.ca-question-body, .ca-questions');
  if (!question) return { height, least: height };
  const style = getComputedStyle(question);
  const floor = style.flexShrink === '0' ? question.offsetHeight : Math.min(question.offsetHeight, parseFloat(style.minHeight) || 0);
  return { height, least: height - (question.offsetHeight - floor) };
}

export function QuestionsCard({ owner, card, folded = false, grows = true, className, children, ...rest }: QuestionsCardProps) {
  const self = useRef<HTMLDivElement>(null);
  const height = useCardHeight(owner, card);
  const drags = grows && !folded;
  const dragged = drags && height !== null;
  return (
    <div {...rest} ref={self} className={cx('ca-composer is-approval is-questions ca-questions-card', className, folded && 'is-folded', dragged && 'is-dragged')} style={dragged ? ({ '--card-h': `${height}px` } as CSSProperties) : undefined}>
      {drags && (
        <TopGrip
          className="ca-questions-grip"
          label="Drag to resize the questions"
          title="Drag to resize, double-click to reset"
          start={() => (self.current ? tallness(self.current) : { height: 0, least: 0 })}
          onHeight={(to) => setCardHeight(owner, card, to)}
          onReset={() => setCardHeight(owner, card, null)}
        />
      )}
      {children}
    </div>
  );
}
