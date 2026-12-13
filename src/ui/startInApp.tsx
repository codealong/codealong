// A separate start, only for text in a local worktree. It never changes where Return
// starts a session, or what Codealong uses for a reply, helper, schedule or remote start.
import { useRef, type RefObject } from 'react';
import { hideQuick, startInApp } from '../api';
import { errorText } from '../report';
import { writtenFor } from '../skills';
import { Icon } from './primitives';
import type { QuickActionsArgs } from './useQuickActions';

export interface AppStartChoice {
  opening: number;
  name: string;
  title: string;
  disabled: boolean;
  launch: () => Promise<void>;
}

export function appStartFor(args: QuickActionsArgs, reopen: (restore: () => void) => void, opensNow: RefObject<number>): AppStartChoice | null {
  const { board, startLane: lane, account, harness, modelNow: model, effortNow: effort, text, skillNow } = args;
  const target = board?.apps.sessionTarget;
  if (!target || !account || !target.accounts.includes(account) || !lane || lane.device || lane.startsChats || args.deviceInfo || args.improve || args.todoIds.length) return null;
  const prompt = skillNow && harness ? writtenFor(text, [skillNow.skill], harness) : text;
  const why = args.attached.length ? 'Remove attachments to send text only.' : !prompt.trim() ? 'Write a first prompt.' : args.hearingHere || args.addingNow ? 'Finish the current action first.' : null;
  const opening = opensNow.current;
  return {
    opening,
    name: target.name,
    title: why ?? `Start ${account} in ${target.name} in ${lane.path}`,
    disabled: !!why,
    launch: async () => {
      args.keepPrompt(args.fullPrompt);
      args.clearPrompt();
      args.setError(null);
      args.setActiveKey(null);
      void hideQuick();
      try {
        await startInApp({ target: target.name, laneId: lane.id, account, model, effort, prompt });
      } catch (error) {
        // Even an empty box can belong to another project now. Its routing may send
        // whatever lands in the box to that project's decision model.
        if (opensNow.current !== opening || args.fullPromptNow.current) return;
        reopen(() => {
          args.setText(text);
          args.setError(errorText(error));
        });
      }
    },
  };
}

export function AppStartButton({ choice, listen, newWorktree }: { choice?: AppStartChoice | null; listen: boolean; newWorktree: boolean }) {
  const pending = useRef<number | null>(null);
  if (!choice || listen) return null;
  return (
    <button
      type="button"
      className="ca-quick-chip"
      title={newWorktree ? 'Choose an existing worktree.' : choice.title}
      disabled={newWorktree || choice.disabled}
      onClick={() => {
        if (pending.current === choice.opening) return;
        pending.current = choice.opening;
        void choice.launch().finally(() => {
          if (pending.current === choice.opening) pending.current = null;
        });
      }}
    >
      <Icon name="app" size={14} />
      <span>Start in {choice.name}</span>
    </button>
  );
}
