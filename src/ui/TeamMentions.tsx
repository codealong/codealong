import { useState, type KeyboardEvent, type SyntheticEvent } from 'react';
import { typed } from '../platform';
import { mine, online, people, person } from '../team';
import { asMembers, botSpans, completeName, completing, inlineMentions, isBot, knownBots, mentionPeople, mentionsIn, type MentionBot } from '../teamMentions';
import { useTeamBots, yourCopy } from '../teamBots';
import type { TeamPost, TeamView } from '../types';
import { SlashList } from './SlashList';

type Field = HTMLInputElement | HTMLTextAreaElement;

/** The teammates an @ names in a box, listed as it's typed, and with `bots`, the bots the team may
 *  ask there (teamMentions.ts `teamBots`): `ids` the people named, whom the post mentions, and
 *  `asked` the bots, which answer in its thread. */
export function useTeamMentions(view: TeamView | undefined, body: string, edit: (text: string) => void, direct?: string, bots: MentionBot[] = []) {
  const [cursor, setCursor] = useState<{field: Field; at: number}>();
  const [pick, setPick] = useState(0);
  const people = mentionPeople(view, direct);
  const members = [...people, ...asMembers(bots)];
  const {ids, asked} = mentionsIn(body, people, bots);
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
  const about = (id: string) => {
    const bot = bots.find((b) => asMembers([b])[0].id === id);
    if (!bot) return online(view!, id) ? 'Online' : 'Offline';
    if (bot.shared) return yourCopy(bot.shared) ? 'Your copy answers in the thread' : 'Shared by the team: add your copy first';
    return (mine(view!, bot.computer) ? 'Your bot' : person(view!, bot.computer) + '’s bot') + ': answers in the thread';
  };
  const menu = list && view && <SlashList sigil="@" label="Mention a teammate or a bot" active={selected} onHover={setPick} onPick={(o) => complete(o.name)}
    options={list.options.map(({name, id}) => ({id, name, about: about(id)}))} />;
  return {ids, asked, menu, onSelect, onKeyDown, close: () => setCursor(undefined)};
}

/** A message's text with the people it mentions picked out, and the bots it asks. */
export function MentionText({view, post}: {view: TeamView; post: TeamPost}) {
  const shared = useTeamBots();
  // The people it mentions and the bots it asks, each by their own rules; where both read one
  // name, the first found keeps it.
  const found = [...inlineMentions(post.body, people(view)).filter(({id}) => post.mention.includes(id)), ...botSpans(post.body, knownBots(view, shared))]
    .sort((a, b) => a.start - b.start || b.end - a.end);
  const spans = found.filter((s, i) => !found.slice(0, i).some((t) => s.start < t.end));
  const separate = post.mention.filter((id) => !spans.some((s) => s.id === id));
  let from = 0;
  return <>{separate.map((k) => <strong key={k}>@{mine(view, k) ? 'You' : person(view, k)} </strong>)}
    {spans.map(({id, start, end}) => {
      const prefix = post.body.slice(from, start);
      from = end;
      return <span key={start}>{prefix}<strong className={isBot(id) ? 'is-bot' : undefined} title={isBot(id) ? 'A bot: it answers in the thread' : person(view, id)}>
        {post.body.slice(start, end)}</strong></span>;
    })}{post.body.slice(from)}</>;
}
