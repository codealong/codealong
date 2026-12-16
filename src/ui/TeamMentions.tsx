import { useState, type KeyboardEvent, type SyntheticEvent } from 'react';
import { typed } from '../platform';
import { mine, people, person } from '../team';
import { completing, inlineMentions, mentioned, mentionPeople } from '../teamMentions';
import type { TeamPost, TeamView } from '../types';

type Field = HTMLInputElement | HTMLTextAreaElement;

export function useTeamMentions(view: TeamView | undefined, body: string, edit: (text: string) => void, direct?: string) {
  const [cursor, setCursor] = useState<{field: Field; at: number}>();
  const [pick, setPick] = useState(0);
  const members = mentionPeople(view, direct);
  const ids = mentioned(body, members);
  const list = cursor && completing(body, cursor.at, members);
  const selected = list && pick < list.options.length ? pick : 0;
  const onSelect = (e: SyntheticEvent<Field>) => {
    const field = e.currentTarget;
    setCursor(field.selectionStart === field.selectionEnd ? {field, at: field.selectionStart ?? -1} : undefined);
    setPick(0);
  };
  const complete = (name: string) => {
    if (!cursor || !list) return;
    const before = body.slice(0, list.start) + name + ' ';
    edit(before + body.slice(cursor.at).trimStart());
    setCursor(undefined);
    const field = cursor.field;
    field.focus();
    requestAnimationFrame(() => field.setSelectionRange(before.length, before.length));
  };
  const onKeyDown = (e: KeyboardEvent<Field>) => {
    if (!list || e.nativeEvent.isComposing || !typed(e) || e.shiftKey) return false;
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      setPick((selected + (e.key === 'ArrowDown' ? 1 : -1) + list.options.length) % list.options.length);
    } else if (e.key === 'Tab' || (e.key === 'Enter' && !list.whole)) {
      complete(list.options[selected].name);
    } else if (e.key === 'Escape') setCursor(undefined);
    else return false;
    e.preventDefault();
    e.stopPropagation();
    return true;
  };
  const menu = list && <div className="ca-mention-options" role="group" aria-label="Mention a teammate">
    {list.options.map(({name, id}, i) =>
      <button type="button" key={id} aria-pressed={selected === i} onMouseDown={(e) => e.preventDefault()} onClick={() => complete(name)}>@{name}</button>)}
  </div>;
  return {ids, menu, onSelect, onKeyDown, close: () => setCursor(undefined)};
}

export function MentionText({view, post}: {view: TeamView; post: TeamPost}) {
  const spans = inlineMentions(post.body, people(view)).filter(({id}) => post.mention.includes(id));
  const separate = post.mention.filter((id) => !spans.some((s) => s.id === id));
  let from = 0;
  return <>{separate.map((k) => <strong key={k}>@{mine(view, k) ? 'You' : person(view, k)} </strong>)}
    {spans.map(({id, start, end}) => {
      const prefix = post.body.slice(from, start);
      from = end;
      return <span key={start}>{prefix}<strong title={person(view, id)}>{post.body.slice(start, end)}</strong></span>;
    })}{post.body.slice(from)}</>;
}
