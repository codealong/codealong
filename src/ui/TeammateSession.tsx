// What a project team says about a session, in the session's own panel (SessionPanel.tsx): its
// comments as cards in its conversation, each where its time falls (sessionComments.ts), and, for a
// teammate's session, read only, the box that adds one where the reply box would be. Comments go
// to the team's discussion of that session, which the people sharing it read in theirs: never to
// the session's agent. Only the main window has a team (ProjectTeam.tsx), so other windows show
// neither.
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { absolute, ago } from '../format';
import { commentsOf, type Comment, type ThreadNote } from '../sessionComments';
import { canPost } from '../team';
import type { Lane, PostAction, Session, TeamView } from '../types';
import { useLatest } from '../latest';
import { useSessionRoom, type Change } from './ProjectTeam';
import { MentionText, useTeamMentions } from './TeamMentions';
import { BoxText, cx, Icon } from './primitives';

/** How a comment's card says what it was, where it was more than a comment. */
const DID: Record<PostAction, string> = {
  discuss: 'commented',
  suggest: 'suggested',
  handoff: 'handed it off',
  approve: 'said it looks good',
  changes: 'asked for changes',
  resolve: 'resolved it',
};

/** The most lines the box grows to, as a reply box does. */
const LINES = 8;

/** Unsent comments, by session, while the window is open: going to another session and back
 *  keeps what you were writing. */
const unsent = new Map<string, string>();

/** A session's comments, as notes for its conversation, and for a teammate's, the box to write one
 *  in. One drawn is read (`useSeen`): the team's unread count goes down by it, and not by one the
 *  conversation holds back for a page not read yet. */
export function useSessionTalk(s: Session, lane: Lane, now: number): { notes: readonly ThreadNote[]; box: ReactNode } {
  const found = useSessionRoom(s.key, lane.project);
  const view = found?.room.view;
  const topic = found?.topic;
  const comments = useMemo(() => (view && topic ? commentsOf(view, topic) : []), [view, topic]);
  const seen = useSeen(found?.room.change);
  const notes = useMemo(() => (view ? comments.map((c) => ({ id: c.id, at: c.at, node: <CommentCard key={c.id} c={c} view={view} now={now} onShown={seen} /> })) : []), [comments, view, now, seen]);
  const box = lane.teammate ? <CommentBox session={s} name={lane.teammate.name} found={found} /> : null;
  return { notes, box };
}

/** Marks comments read as their cards are drawn, those drawn together at once, while the window
 *  shows. A failure says so itself (ProjectTeam.tsx `useActions`). */
function useSeen(change: Change | undefined): (c: Comment) => void {
  const latest = useLatest(change);
  const [batch] = useState(() => ({ ids: new Set<string>(), timer: 0 }));
  useEffect(() => () => window.clearTimeout(batch.timer), [batch]);
  return useCallback(
    (c: Comment) => {
      if (!c.unread || document.hidden) return;
      batch.ids.add(c.id);
      window.clearTimeout(batch.timer);
      batch.timer = window.setTimeout(() => {
        const ids = [...batch.ids];
        batch.ids.clear();
        void latest.current?.({ kind: 'seen', ids });
      }, 100);
    },
    [batch, latest],
  );
}

function CommentCard({ c, view, now, onShown }: { c: Comment; view: TeamView; now: number; onShown: (c: Comment) => void }) {
  useEffect(() => onShown(c), [c, onShown]);
  return (
    <div className={cx('ca-comment', c.mine && 'is-mine')} id={`ca-comment-${c.id}`}>
      <div className="ca-comment-by">
        <Icon name="message-circle" size={12} />
        <strong>{c.by}</strong>
        <span>{DID[c.action]}</span>
        <time title={absolute(c.at)}>{ago(c.at, now)}</time>
      </div>
      <div className="ca-comment-text">
        <MentionText view={view} post={c.message.post} />
      </div>
    </div>
  );
}

/** Where a teammate's session's reply box would be: a box that writes a comment for the team, as
 *  the reply box looks, saying who reads it. Read only, without leave to comment. */
function CommentBox({ session: s, name, found }: { session: Session; name: string; found: ReturnType<typeof useSessionRoom> }) {
  const [body, setBody] = useState(() => unsent.get(s.key) ?? '');
  const write = (text: string) => {
    unsent.set(s.key, text);
    setBody(text);
  };
  const box = useRef<HTMLTextAreaElement>(null);
  const view = found?.room.view;
  const mentions = useTeamMentions(view, body, write);
  if (!found || !view) {
    return (
      <p className="ca-sessinsp-remote" role="status">
        Reading {name}’s team…
      </p>
    );
  }
  if (!canPost(view, found.topic)) {
    return (
      <p className="ca-sessinsp-remote" role="status">
        {name}’s session is read only for you: the team’s host can let you comment.
      </p>
    );
  }
  const { room, topic } = found;
  const empty = !body.trim();
  const send = async () => {
    if (empty || room.busy) return;
    const post = { topic, action: 'discuss' as const, body: body.trim(), mention: mentions.ids, link: null, reply: null, anchor: null };
    if ((await room.change({ kind: 'post', post })) !== false) write('');
    box.current?.focus();
  };
  return (
    <div className="ca-composer is-comment">
      {mentions.menu}
      <div
        className="ca-composer-field"
        onMouseDown={(e) => {
          if ((e.target as Element).closest('button, textarea')) return;
          e.preventDefault();
          box.current?.focus();
        }}
      >
        <BoxText
          ref={box}
          value={body}
          lines={LINES}
          hint={`Comment on ${name}’s session`}
          aria-label={`Comment on ${s.title}`}
          readOnly={room.busy}
          onChange={(e) => write(e.target.value)}
          onSelect={mentions.onSelect}
          onBlur={mentions.close}
          onKeyDown={(e) => {
            if (mentions.onKeyDown(e)) return;
            if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault();
              void send();
            }
          }}
        />
        <div className="ca-composer-footrow">
          <div className="ca-composer-tools ca-composer-who">
            <span className="ca-comment-for" title={`What you write here goes to the team, where ${name} reads it beside the session. ${name}’s agent never sees it. @ names a teammate to tell them.`}>
              <Icon name="message-circle" size={12} />
              For the team, not {name}’s agent
            </span>
          </div>
          <div className="ca-composer-buttons">
            <button type="button" className="ca-composer-send" aria-label="Comment" title="Comment (⏎)" disabled={empty || room.busy} onClick={() => void send()}>
              <Icon name="arrow-up" size={16} stroke={2} />
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
