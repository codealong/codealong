// What a bot keeps watch over, in its settings (BotDialog.tsx): nothing, All projects or one of
// your projects, as an orchestrator does (orchestrators.ts). Picked for a new bot with no standing
// prompt yet, the bot is filled in as an orchestrator for it (calls.rs `bot_template`): its name,
// a compass, the prompt that has it run a tick of the skill's orchestrate.md, and leave only to
// read, tag and suggest; picked again, what was filled in follows it, and what you wrote stays.
// Saved, the watch follows the bot (`keepWatch`).

import { useMemo, useRef, useState, type Dispatch, type SetStateAction } from 'react';
import { botTemplate } from '../api';
import { useLatest } from '../latest';
import { keepWatch, watchChoices, watchOf, watchValue } from '../orchestrators';
import { ALL_PROJECTS } from '../quick';
import type { Board, Bot, BotItem } from '../types';

export function useBotWatch(bot: BotItem | null, board: Board, draft: Bot, setDraft: Dispatch<SetStateAction<Bot>>, chooseFace: (emoji: string) => void) {
  const was = watchOf(board.schedules, bot?.id ?? '');
  const [value, setValue] = useState(() => watchValue(was));
  const latest = useLatest(draft);
  // What the template filled in last, to tell from what you wrote.
  const filled = useRef<{ name: string; prompt: string } | null>(null);
  const choices = useMemo(() => {
    const all = watchChoices(board.projects, board.schedules, board.bots ?? [], bot?.id ?? '');
    // One it keeps watch over that the board no longer lists stays a choice, as it is.
    return all.some((c) => c.id === value) ? all : [...all, { id: value, label: `Keeps watch over ${value}` }];
  }, [board.projects, board.schedules, board.bots, bot?.id, value]);
  const pick = (to: string) => {
    setValue(to);
    if (bot || !to) return;
    botTemplate(to === ALL_PROJECTS ? null : to).then(
      (t) => {
        // Written already, it's yours: only a prompt that's empty or the template's is filled in,
        // and a name that's empty or the template's.
        const was = filled.current;
        const d = latest.current;
        if (!t || (d.prompt.trim() && d.prompt !== was?.prompt)) return;
        const name = !d.name.trim() || d.name === was?.name ? t.name : d.name;
        filled.current = { name: t.name, prompt: t.prompt };
        setDraft((d) => ({ ...d, name, prompt: t.prompt, folder: t.folder, freshAfter: t.freshAfter, heard: t.heard, may: t.may }));
        if (t.emoji) chooseFace(t.emoji);
      },
      // Not filled in, it's a new bot like any other: its prompt is yours to write.
      () => {},
    );
  };
  return {
    value,
    choices,
    pick,
    /** Whether these are the instructions a watch filled in, with nothing of yours in them. */
    wrote: (prompt: string) => !!filled.current && prompt.trim() === filled.current.prompt.trim(),
    /** Saved, it would keep watch over something other than it does now. */
    changed: value !== watchValue(was),
    /** Has the bot saved as `id` keep watch over what was picked. */
    apply: (id: string) => keepWatch(id, was, value),
  };
}
