// What a tool call says in a session's conversation (ui/ThreadRows.tsx): a line of its own, and,
// with the calls beside it, the line their run folds into. A command goes by what its agent said
// it's for, where its harness has it say (`TranscriptItem.about`: Claude Code does for nearly
// every one), with the command after it: "Ran 28 commands" says how many, not what they did.

import type { ToolCall } from './turnFolds';
import { fileInLine } from './filePaths';
import type { TranscriptItem } from './types';

/** What a command only sets up: the folder it goes to, its shell's options, a name it gives
 *  something. A value that runs a command of its own (`$(…)`) is work, and stays. */
const SETUP = /^(?:cd[ \t]+(?:"[^"]*"|'[^']*'|[^\s;&|]+)|set[ \t]+[-+][A-Za-z][^\n;&|]*|(?:export\s+)?[A-Za-z_]\w*=(?:"(?:[^"$`]|\$(?!\())*"|'[^']*'|(?:[^\s;&|"'`$()]|\$(?!\())*))[ \t]*(?:&&|;|\n)\s*/;

/** As much of a command as a line can show. */
const COMMAND_MAX = 240;

/** A command on one line, from where it starts to do something: agents open one after another
 *  with the same long setup, which made a run of them read as one line over and over. The whole
 *  command is in the call. */
export function commandOf(input: string): string {
  let rest = input.trim();
  for (let m = SETUP.exec(rest); m && m[0].length < rest.length; m = SETUP.exec(rest)) rest = rest.slice(m[0].length);
  const line = rest.replace(/\s+/g, ' ');
  return line.length > COMMAND_MAX ? `${line.slice(0, COMMAND_MAX).trimEnd()}…` : line;
}

/** The parts of a call's line: `words` as Markdown's inline code reads, then the `command` it
 *  ran, when it's one, or in its place what went `wrong`, for one that says what it's for
 *  (`about`: the words are its agent's own for it). `code`: what a failed one exited with. */
export interface CallLine {
  words: string;
  command: string | null;
  wrong: string | null;
  code: string | null;
  about: boolean;
}

/** What a call's line shows, and what ⌘F finds in it (threadFind.ts), from the call and its
 *  `result`: worked out here for both, so the find opens a fold for what's in view once it's open. */
export function callLine(it: TranscriptItem, result?: TranscriptItem): CallLine {
  const { code, line } = it.failed || result?.failed ? whyFailed(it.output ?? result?.output) : { code: null, line: null };
  const command = it.input?.trim() ? commandOf(it.input) : null;
  if (it.about) return { words: it.about, command: line ? null : command, wrong: line, code, about: true };
  if (it.shell && command) return { words: `${it.text.split(' · ')[0]} · `, command, wrong: null, code, about: false };
  return { words: it.text, command: null, wrong: null, code, about: false };
}

/** A line that names a file, around its name (filePaths.ts `fileInLine`), as words read: "Read
 *  main.rs". */
export function fileLine(it: TranscriptItem, file: string): ReturnType<typeof fileInLine> {
  const parts = fileInLine(it.text, file);
  return { ...parts, before: parts.before.replace(/^(Read|Edit|Write) · $/, '$1 ') };
}

/** Names as a list says them: the first two, and how many more. */
const listed = (names: string[]): string => (names.length < 3 ? names.join(' and ') : `${names[0]}, ${names[1]} and ${names.length - 2} more`);

/** Whether a tool, by its name, runs a subagent. Claude Code's TaskUpdate, TaskStop and TaskCreate
 *  keep its task list and its background work, and ListAgents only lists: none of them runs one. */
export const runsSubagent = (name: string) => /^(task|agent)$|sub_?agent|spawn_?agent/i.test(name);

/** What one call says of itself in its run's line; null for one that has only its tool's name or
 *  its command to say, which the run's count covers. */
function phraseOf(it: TranscriptItem): string | null {
  if (it.about) return it.about;
  const [tool, ...rest] = it.text.split(' · ');
  if (it.file) return `${tool} ${fileInLine(it.text, it.file).name}`;
  // A subagent's line is what it was asked for.
  if (runsSubagent(tool) && rest.length > 0) return rest.join(' · ');
  return null;
}

/** What a run of calls did, in the order it did it, as phrases: each command by what it was for,
 *  files read one after another as one phrase. None when most of its commands don't say what
 *  they're for (Codex's), whose run says how many it ran instead (turnFolds.ts `summarizeTools`). */
export function phrasesOf(calls: ToolCall[]): string[] {
  const commands = calls.filter((c) => c.item.shell || c.item.about);
  if (commands.filter((c) => c.item.about).length * 2 < commands.length) return [];
  const said: string[] = [];
  let read: string[] = [];
  const flush = () => {
    if (read.length > 0) said.push(`Read ${listed(read)}`);
    read = [];
  };
  for (const { item } of calls) {
    if (item.file && /^Read · /.test(item.text)) {
      const { name } = fileInLine(item.text, item.file);
      if (!read.includes(name)) read.push(name);
      continue;
    }
    const phrase = phraseOf(item);
    if (!phrase) continue;
    flush();
    if (said[said.length - 1] !== phrase) said.push(phrase);
  }
  flush();
  return said;
}

const EXIT = /^\s*(?:Error: )?Exit code (\d+)\b/;
const WRONG = /\b(?:error|fatal|panicked|failed|failure|not found|no such|no matches|denied|refused|cannot|can[’']t|couldn[’']t|unable|timed out|invalid|unknown)\b/i;
const NONE_WRONG = /\b(?:0|no) (?:errors?|failed|failures?)\b/i;

/** Why a call failed, from what it printed: the code it exited with, and the line that says what
 *  went wrong. No line when none does: a command that printed what it was asked for and then
 *  exited 1 (a `grep` with nothing left to find) has nothing to say. */
export function whyFailed(output: string | null | undefined): { code: string | null; line: string | null } {
  const text = output ?? '';
  const code = EXIT.exec(text)?.[1] ?? null;
  const lines = text
    .replace(EXIT, '')
    .split('\n')
    .map((l) => l.trim())
    .filter(Boolean);
  // A Python traceback says what went wrong last.
  const said = lines[0]?.startsWith('Traceback (') ? lines[lines.length - 1] : lines.find((l) => WRONG.test(l) && !NONE_WRONG.test(l));
  return { code, line: said ? said.slice(0, COMMAND_MAX) : null };
}
