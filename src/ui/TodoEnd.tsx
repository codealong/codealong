// The end of a todo's one-line row (TodoView.tsx): what's wrong with its PRs, who's on it, its labels
// as dots, when it's due in a column of its own, and then its project and its PRs in the columns
// every list has (RowEnd.tsx, SessionPrs.tsx). Its PRs are its sessions' open ones.

import { useContext, useMemo } from 'react';
import { helperAtWork, isOpenPr, workedOn } from '../lanes';
import { prStand } from '../prStatus';
import { todoDue } from '../rowEnds';
import { todoPr, type TodoItem } from '../todos';
import type { Label, Lane, Pr, Session, TodoHint } from '../types';
import { BoardPrs, cx, SessionGlyph } from './primitives';
import { EndWords, LabelDots, ProjectTile } from './RowEnd';
import { PrsElsewhere, SessionPrs, useRowPrs } from './SessionPrs';

/** A todo's PRs as its row has them: the open ones its sessions worked on, and its own (`todoPr`). */
export function useTodoPrs(item: TodoItem, keys: readonly string[]) {
  const board = useContext(BoardPrs);
  const elsewhere = useContext(PrsElsewhere);
  const own = todoPr(item);
  const prs = useMemo(() => {
    const out: Pr[] = [...board.values()].filter((p) => isOpenPr(p) && keys.some((k) => workedOn(p, k, elsewhere)));
    return own && isOpenPr(own) && !out.some((p) => p.url === own.url) ? [...out, own] : out;
  }, [board, elsewhere, keys, own]);
  return useRowPrs(prs);
}

interface TodoEndProps {
  item: TodoItem;
  now: number;
  hint?: TodoHint;
  onOpenSession: (lane: Lane, session: Session) => void;
  onShowPr: (pr: Pr) => void;
  onOpenPr: (pr: Pr) => void;
  onFilterLabel: (label: Label) => void;
}

export function TodoEnd({ item, now, hint, onOpenSession, onShowPr, onOpenPr, onFilterLabel }: TodoEndProps) {
  const { todo } = item;
  const open = todo.status !== 'done' && !todo.archivedAt;
  const on = item.sessions.filter(({ session }) => !session.archived);
  const joined = item.sessions.map(({ session }) => session.key).join('\n');
  const keys = useMemo(() => (joined ? joined.split('\n') : []), [joined]);
  const prs = useTodoPrs(item, keys);
  const lead = prs[0] && prStand(prs[0]);
  const due = todoDue(todo, now);
  const alone = todo.status === 'in-progress' && on.length === 0;
  // The ones at work or waiting on you first.
  const shown = [...on].sort((a, b) => Number(helperAtWork(b.session)) - Number(helperAtWork(a.session))).slice(0, 3);
  return (
    <span className="ca-rowend">
      <span className="ca-rowend-words">
        {open && shown.length > 0 && (
          <span className="ca-rowend-who">
            {shown.map(({ lane, session }) => (
              <span
                key={session.key}
                className="ca-todoend-on"
                title={`${session.title} · ${session.account}\nDouble-click to open it`}
                onDoubleClick={(e) => {
                  e.stopPropagation();
                  onOpenSession(lane, session);
                }}
              >
                <SessionGlyph s={session} size={11} />
              </span>
            ))}
          </span>
        )}
        {open && alone && <EndWords word={{ text: todo.pending.length > 0 ? 'Waiting for the session' : 'No agent' }} />}
        {open && lead?.says && <EndWords word={{ text: lead.says, tone: lead.tone }} title={`#${prs[0].number} ${prs[0].title}`} />}
        {open && hint && <EndWords word={{ text: 'Looks done' }} title={`Looks done: ${hint.why}. Mark it done, or say not yet, in the panel.`} />}
      </span>
      <LabelDots labels={item.labels} onFilter={onFilterLabel} />
      <span className={cx('ca-todoend-due', due && `is-${due.tone}`)} title={due?.title}>
        {due?.text}
      </span>
      <ProjectTile project={todo.project} />
      <SessionPrs prs={prs} sessionKeys={keys} now={now} acts={{ onShow: onShowPr, onOpen: onOpenPr }} />
    </span>
  );
}
