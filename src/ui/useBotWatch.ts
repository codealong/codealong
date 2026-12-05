// What a bot keeps watch over, in its settings (BotDialog.tsx): nothing, All projects or one of
// your projects, as an orchestrator does (orchestrators.ts). Picked for a new bot with no standing
// prompt yet, the bot is filled in as an orchestrator for it (calls.rs `bot_template`): its name,
// a compass, the prompt that has it run a tick of the skill's orchestrate.md, and leave only to
// read, tag and suggest. Saved, the watch follows the bot (`keepWatch`).

import { useMemo, useState, type Dispatch, type SetStateAction } from 'react';
import { botTemplate } from '../api';
import { useLatest } from '../latest';
import { keepWatch, watchChoices, watchOf, watchValue } from '../orchestrators';
import { ALL_PROJECTS } from '../quick';
import type { Board, Bot, BotItem } from '../types';

export function useBotWatch(bot: BotItem | null, board: Board, draft: Bot, setDraft: Dispatch<SetStateAction<Bot>>, chooseFace: (emoji: string) => void) {
  const was = watchOf(board.schedules, bot?.id ?? '');
  const [value, setValue] = useState(() => watchValue(was));
  const latest = useLatest(draft);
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
        // Written already, it's yours: only a bot with no standing prompt yet is filled in.
        if (!t || latest.current.prompt.trim()) return;
        setDraft((d) => ({ ...d, name: d.name.trim() ? d.name : t.name, prompt: t.prompt, folder: t.folder, freshAfter: t.freshAfter, quiet: t.quiet, may: t.may }));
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
    /** Has the bot saved as `id` keep watch over what was picked. */
    apply: (id: string) => keepWatch(id, was, value),
  };
}
