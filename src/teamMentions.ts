// Resolve names only inside the selected project, once per person, never by
// substring. Keep the original spelling in text and use member ids for delivery.
import { mine, people, personId } from './team';
import type { ProjectMember, TeamView } from './types';

export function mentionPeople(view?: TeamView, direct?: string) {
  if (!view) return [];
  return people(view).filter((m) => !mine(view, m.id) && (!direct || m.id === personId(view, direct)));
}

function handles(members: ProjectMember[]) {
  const names = new Map<string, string | null>();
  const aliases = new Map<string, string | null>();
  for (const {id, name} of members) {
    const full = name.toLowerCase();
    names.set(full, names.has(full) ? null : id);
    const first = full.split(/\s/)[0];
    aliases.set(first, aliases.has(first) ? null : id);
  }
  // A full name takes precedence even when it is somebody else's first name.
  for (const [first, id] of aliases) if (!names.has(first)) names.set(first, id);
  return [...names].sort(([a], [b]) => b.length - a.length);
}

export function inlineMentions(body: string, members: ProjectMember[]) {
  const matches: {start: number; end: number; id: string}[] = [];
  if (!body.includes('@')) return matches;
  const names = handles(members);
  for (const token of body.matchAll(/(?:^|[\s([{"“‘])@/gu)) {
    const at = token.index + token[0].length;
    const tail = body.slice(at, at + 64).toLowerCase();
    const name = names.find(([key]) => tail.startsWith(key) && !/^[\p{L}\p{M}\p{N}_@/-]|^\.[\p{L}\p{N}_]/u.test(tail.slice(key.length)));
    if (name?.[1]) matches.push({start: at - 1, end: at + name[0].length, id: name[1]});
  }
  return matches;
}

export function mentioned(body: string, members: ProjectMember[]) {
  return [...new Set(inlineMentions(body, members).map((m) => m.id))];
}

// Preserve line breaks, indentation and punctuation following a mention.
export function completeName(body: string, start: number, caret: number, name: string) {
  const suffix = body.slice(caret);
  const space = !suffix || !/^[\s.,!?:;)]/u.test(suffix);
  const prefix = body.slice(0, start) + name + (space ? ' ' : '');
  return {text: prefix + suffix, caret: prefix.length + Number(suffix.startsWith(' '))};
}

export function completing(body: string, caret: number, members: ProjectMember[]) {
  if (caret < 0 || !members.length) return;
  const word = /(?:^|[\s([{"“‘])@([\p{L}\p{M}\p{N}_.-]*)$/u.exec(body.slice(0, caret));
  if (!word || /^[\p{L}\p{N}_.-]/u.test(body.slice(caret))) return;
  const prefix = word[1].toLowerCase();
  const options = members.filter((m) => m.name.toLowerCase().startsWith(prefix));
  if (!options.length) return;
  options.sort((a, b) => Number(b.name.toLowerCase() === prefix) - Number(a.name.toLowerCase() === prefix));
  const start = caret - word[1].length;
  return {options, start, whole: mentioned('@' + prefix, members).length > 0};
}
