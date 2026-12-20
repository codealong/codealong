// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { act, mountHook, settle } from '../testing/dom';
import { usePressedLeave } from './TodoView';

// Todo's box, left empty, goes away (TodoView.tsx `usePressedLeave`): at once when the keyboard
// takes the focus, but after a press elsewhere only once the press is done, so the list doesn't
// move up from under the pointer before the press's click lands.
describe('usePressedLeave', () => {
  const setup = () => {
    const input = document.body.appendChild(document.createElement('input'));
    const left: number[] = [];
    const leaveAfterPress = mountHook(() => usePressedLeave(() => void left.push(1))).current;
    input.focus();
    const blur = () => {
      input.blur();
      leaveAfterPress(input);
    };
    const pointer = (type: string) => act(() => void document.body.dispatchEvent(new Event(type, { bubbles: true })));
    return { input, left, blur, pointer };
  };

  it('leaves at once when the keyboard takes the focus', () => {
    const { left, blur } = setup();
    blur();
    expect(left).toEqual([1]);
  });

  it('leaves after a press elsewhere is done, not as it starts', async () => {
    const { left, blur, pointer } = setup();
    pointer('pointerdown');
    blur();
    await settle();
    expect(left).toEqual([]);
    pointer('pointerup');
    await settle();
    expect(left).toEqual([1]);
    // Once only: another press later leaves nothing more.
    pointer('pointerdown');
    pointer('pointerup');
    await settle();
    expect(left).toEqual([1]);
  });

  it('stays when the press puts the caret back in it, or words are in it by then', async () => {
    const { input, left, blur, pointer } = setup();
    pointer('pointerdown');
    blur();
    input.focus();
    pointer('pointerup');
    await settle();
    expect(left).toEqual([]);
    pointer('pointerdown');
    blur();
    input.value = 'Write the notes';
    pointer('pointerup');
    await settle();
    expect(left).toEqual([]);
  });
});
