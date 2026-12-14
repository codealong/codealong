// The optional Runs in destination for text in a local worktree. The receiving app
// owns the session. It can't be saved as an account's default or sent to another Mac.
import { useRef, type RefObject } from 'react';
import { hideQuick, startInApp } from '../api';
import { errorText } from '../report';
import { writtenFor } from '../skills';
import type { useStartPicks } from '../useStartChoice';
import type { QuickActionsArgs } from './useQuickActions';

export interface AppStartChoice {
  name: string;
  selected: boolean;
  title: string;
  why: string | null;
  pick: () => void;
  launch: () => Promise<void>;
}

export function useAppStart(args: QuickActionsArgs, picks: ReturnType<typeof useStartPicks>, reopen: (restore: () => void) => void, opensNow: RefObject<number>): AppStartChoice | null {
  const pending = useRef<number | null>(null);
  const { board, startLane: lane, account, harness, modelNow: model, effortNow: effort, text, skillNow } = args;
  const target = board?.apps.sessionTarget;
  // Pin the name through config and account changes. A missing or incompatible target
  // must leave the prompt in the panel, never send it to a different destination.
  const name = picks.appName ?? target?.name;
  const local = lane && !lane.device && !lane.startsChats && !args.deviceInfo && !args.improve && !args.todoIds.length;
  if (!name || (!local && !picks.appName)) return null;
  const prompt = skillNow && harness ? writtenFor(text, [skillNow.skill], harness) : text;
  const problem = () => {
    if (!target || name !== target.name) return `${name} is no longer configured. Choose another destination.`;
    if (args.improve || args.todoIds.length) return 'Choose another destination for this task.';
    if (!local || args.newWorktree) return `Choose an existing local worktree for ${name}.`;
    if (!account || !target.accounts.includes(account)) return `Choose ${new Intl.ListFormat('en', { type: 'disjunction' }).format(target.accounts)} for ${name}.`;
    if (args.attached.length) return 'Remove attachments to send text only.';
    if (!prompt.trim()) return 'Write a first prompt.';
    if (args.hearingHere || args.addingNow) return 'Finish the current action first.';
    return null;
  };
  const why = problem();
  const opening = opensNow.current;
  return {
    name,
    selected: !!picks.appName,
    title: why ?? `Start ${account} in ${name} for this prompt`,
    why,
    pick: () => {
      picks.setPlace({ app: name });
      // Let the prompt decide which row leads, including slash completion and history.
      args.setActiveKey(null);
      args.setError(null);
    },
    launch: async () => {
      if (why || !lane || !account || pending.current === opening) return;
      pending.current = opening;
      args.keepPrompt(args.fullPrompt);
      args.clearPrompt();
      args.setError(null);
      args.setActiveKey(null);
      void hideQuick();
      try {
        await startInApp({ target: name, laneId: lane.id, account, model, effort, prompt });
      } catch (error) {
        // Even an empty box can belong to another project now.
        if (opensNow.current !== opening || args.fullPromptNow.current) return;
        reopen(() => {
          args.setText(text);
          args.setError(errorText(error));
        });
      } finally {
        if (pending.current === opening) pending.current = null;
      }
    },
  };
}
