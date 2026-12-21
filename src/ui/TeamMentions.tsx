import { useState, type KeyboardEvent, type SyntheticEvent } from 'react';
import { typed } from '../platform';
import { mine, online, people, person } from '../team';
import { completeName, completing, inlineMentions, mentioned, mentionPeople } from '../teamMentions';
import type { TeamPost, TeamView } from '../types';
import { SlashList } from './SlashList';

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
    const next = completeName(body, list.start, cursor.at, name);
    edit(next.text);
    setCursor(undefined);
    const field = cursor.field;
    field.focus();
    requestAnimationFrame(() => field.setSelectionRange(next.caret, next.caret));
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
  // Listed as a reply box lists the skills a slash names (SlashList.tsx), above the box.
  const menu = list && view && <SlashList sigil="@" label="Mention a teammate" active={selected} onHover={setPick} onPick={(o) => complete(o.name)}
    options={list.options.map(({name, id}) => ({id, name, about: online(view, id) ? 'Online' : 'Offline'}))} />;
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
