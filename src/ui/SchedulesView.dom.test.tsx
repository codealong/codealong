// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { mountHook } from '../testing/dom';
import { useSelectedSectionOpen } from './SchedulesView';

// The schedule selected never folds away (docs/guide.md): its folded section opens as it's
// selected there or moves there, and can be folded again while it's still there.
describe('useSelectedSectionOpen', () => {
  type Props = { section: string | null; selected: string | null };

  it('opens the selected schedule’s folded section, once for each schedule and section', () => {
    const folded = new Set(['paused']);
    const opened: string[] = [];
    const acts = {
      sectionFolded: (id: string) => folded.has(id),
      onOpenSection: (id: string) => {
        opened.push(id);
        folded.delete(id);
      },
    };
    const view = mountHook<void, Props>(({ section, selected }: Props) => useSelectedSectionOpen(section, selected, acts), { section: 'oneOff', selected: 's-1' });
    expect(opened).toEqual([]);
    // Paused, it moves into Paused, which is folded: Paused opens.
    view.rerender({ section: 'paused', selected: 's-1' });
    expect(opened).toEqual(['paused']);
    // Folded again with it still there, Paused stays folded.
    folded.add('paused');
    view.rerender({ section: 'paused', selected: 's-1' });
    expect(opened).toEqual(['paused']);
    // Another schedule selected there (shown from its session, say) opens it again.
    view.rerender({ section: 'paused', selected: 's-2' });
    expect(opened).toEqual(['paused', 'paused']);
    // One in no folding section opens nothing.
    view.rerender({ section: null, selected: 's-3' });
    expect(opened).toEqual(['paused', 'paused']);
  });
});
